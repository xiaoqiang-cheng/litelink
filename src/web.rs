mod settings;
use crate::{
    config::{Peer, Profile, random},
    pty, tls,
};
use anyhow::Result;
use axum::{
    Json, Router,
    body::Body,
    extract::{
        DefaultBodyLimit, Query, State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, Request, StatusCode as Status, header::*},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::{SinkExt, StreamExt};
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    server::conn::auto::Builder,
    service::TowerToHyperService,
};
use serde::Deserialize;
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{RwLock, Semaphore},
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, client::TlsStream};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message as Remote, client::IntoClientRequest, protocol::WebSocketConfig},
};
use tokio_util::sync::CancellationToken;

const LIMIT: usize = 32768;
const HOUR: Duration = Duration::from_secs(3600);
const SHORT: Duration = Duration::from_secs(10);
const COOKIE_PREFIX: &str = "__Host-litelink=";
type App = Arc<Service>;
struct Service {
    instance: String,
    live: RwLock<settings::Live>,
    file: PathBuf,
    pin: String,
    listen: SocketAddr,
    auth: Mutex<Auth>,
    slots: Arc<Semaphore>,
    verifying: Arc<Semaphore>,
    authenticating: Arc<Semaphore>,
    closing: CancellationToken,
}
struct Auth {
    window: Instant,
    attempts: u32,
    active: HashMap<String, (Instant, CancellationToken)>,
}
impl Service {
    fn new(profile: Profile, file: PathBuf, pin: String, listen: SocketAddr) -> Result<App> {
        Ok(Arc::new(Self {
            instance: random::<16>()?,
            live: RwLock::new(settings::Live::new(profile)),
            file,
            pin,
            listen,
            auth: Mutex::new(Auth {
                window: Instant::now(),
                attempts: 0,
                active: HashMap::new(),
            }),
            slots: Arc::new(Semaphore::new(4)),
            verifying: Arc::new(Semaphore::new(2)),
            authenticating: Arc::new(Semaphore::new(8)),
            closing: CancellationToken::new(),
        }))
    }
    async fn authenticate(&self, pass: String) -> Result<CancellationToken, Status> {
        if pass.is_empty() || pass.len() > 256 {
            return Err(Status::UNAUTHORIZED);
        }
        {
            let mut a = self.auth.lock().unwrap();
            if a.window.elapsed() >= Duration::from_secs(60) {
                a.window = Instant::now();
                a.attempts = 0;
            }
            if a.attempts >= 12 {
                return Err(Status::TOO_MANY_REQUESTS);
            }
            a.attempts += 1;
        }
        let permit = self
            .verifying
            .clone()
            .try_acquire_owned()
            .map_err(|_| Status::TOO_MANY_REQUESTS)?;
        let (profile, credentials) = {
            let live = self.live.read().await;
            (live.profile.clone(), live.credentials.clone())
        };
        let ok = tokio::task::spawn_blocking(move || {
            let _guard = permit;
            profile.verify(pass.as_bytes())
        })
        .await
        .unwrap_or(false);
        if ok && !credentials.is_cancelled() {
            Ok(credentials)
        } else {
            Err(Status::UNAUTHORIZED)
        }
    }
    fn session(&self, h: &HeaderMap) -> Result<CancellationToken, Status> {
        let key = cookie(h).ok_or(Status::UNAUTHORIZED)?;
        let a = self.auth.lock().unwrap();
        let (since, token) = a.active.get(key).ok_or(Status::UNAUTHORIZED)?;
        if since.elapsed() >= HOUR || token.is_cancelled() {
            return Err(Status::UNAUTHORIZED);
        }
        Ok(token.clone())
    }
}
fn cookie(h: &HeaderMap) -> Option<&str> {
    h.get(COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|s| s.trim().strip_prefix(COOKIE_PREFIX))
}

#[derive(Deserialize)]
struct Password {
    password: String,
}
async fn login(State(app): State<App>, Json(request): Json<Password>) -> Result<Response, Status> {
    let credentials = app.authenticate(request.password).await?;
    let key = random::<32>().map_err(|_| Status::INTERNAL_SERVER_ERROR)?;
    let mut auth = app.auth.lock().unwrap();
    if credentials.is_cancelled() {
        return Err(Status::UNAUTHORIZED);
    }
    auth.active.retain(|_, (start, _)| start.elapsed() < HOUR);
    if auth.active.len() >= 32 {
        return Err(Status::TOO_MANY_REQUESTS);
    }
    let token = app.closing.child_token();
    auth.active
        .insert(key.clone(), (Instant::now(), token.clone()));
    tokio::spawn(async move {
        if timeout(HOUR, token.cancelled()).await.is_err() {
            token.cancel();
        }
    });
    Ok((
        Status::NO_CONTENT,
        [(
            SET_COOKIE,
            format!("{COOKIE_PREFIX}{key}; Path=/; Secure; HttpOnly; SameSite=Strict"),
        )],
    )
        .into_response())
}
async fn logout(State(app): State<App>, h: HeaderMap) -> Response {
    if let Some(key) = cookie(&h)
        && let Some((_, token)) = app.auth.lock().unwrap().active.remove(key)
    {
        token.cancel();
    }
    (
        Status::NO_CONTENT,
        [(
            SET_COOKIE,
            format!("{COOKIE_PREFIX}; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Strict"),
        )],
    )
        .into_response()
}
pub async fn close(ws: &mut WebSocket, code: u16) {
    let _ = timeout(
        SHORT,
        ws.send(Message::Close(Some(CloseFrame {
            code,
            reason: "".into(),
        }))),
    )
    .await;
}
fn socket(ws: WebSocketUpgrade) -> WebSocketUpgrade {
    ws.max_frame_size(LIMIT)
        .max_message_size(LIMIT)
        .write_buffer_size(0)
        .read_buffer_size(8192)
}
#[derive(Deserialize)]
struct Destination {
    instance: String,
    device: usize,
    revision: u64,
}
async fn terminal(
    State(app): State<App>,
    headers: HeaderMap,
    Query(dest): Query<Destination>,
    ws: WebSocketUpgrade,
) -> Result<Response, Status> {
    let session = app.session(&headers)?;
    let target = {
        let live = app.live.read().await;
        if dest.instance != app.instance || dest.revision != live.revision {
            return Err(Status::CONFLICT);
        }
        if let Some(i) = dest.device.checked_sub(1) {
            Some((
                live.profile.peers.get(i).ok_or(Status::NOT_FOUND)?.clone(),
                live.routes[i].clone(),
            ))
        } else {
            None
        }
    };
    let permit = app
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| Status::SERVICE_UNAVAILABLE)?;
    Ok(socket(ws).on_upgrade(move |ws| async move {
        let _guard = permit;
        tokio::select! {
            _=session.cancelled()=>{},
            _=async{
                if let Some((peer,revoked))=target {
                    tokio::select!{ _=revoked.cancelled()=>{}, _=relay(ws,&peer)=>{} }
                } else {pty::run(ws).await}
            }=>{}
        }
    }))
}

// The target authenticates independently. A bridge can never ask for another hop.
async fn bridge(State(app): State<App>, ws: WebSocketUpgrade) -> Response {
    let Ok(permit) = app.authenticating.clone().try_acquire_owned() else {
        return Status::TOO_MANY_REQUESTS.into_response();
    };
    socket(ws).on_upgrade(move |mut socket| async move {
        let permit = permit;
        let Ok(Some(Ok(Message::Text(pass)))) = timeout(SHORT, socket.recv()).await else {
            return;
        };
        let Ok(credentials) = app.authenticate(pass.to_string()).await else {
            close(&mut socket, 4401).await;
            return;
        };
        drop(permit);
        let Ok(_guard) = app.slots.clone().try_acquire_owned() else {
            close(&mut socket, 4503).await;
            return;
        };
        tokio::select! {
            _=app.closing.cancelled()=>{},
            _=credentials.cancelled()=>{},
            _=timeout(HOUR,pty::run(socket))=>{},
        }
    })
}
async fn target(peer: &Peer) -> Result<WebSocketStream<TlsStream<TcpStream>>> {
    let conn = tls::connect(peer).await?;
    let mut req = format!("wss://{}/bridge", peer.address).into_client_request()?;
    req.headers_mut()
        .insert(ORIGIN, format!("https://{}", peer.address).parse()?);
    let cfg = WebSocketConfig::default()
        .max_message_size(Some(LIMIT))
        .max_frame_size(Some(LIMIT));
    Ok(
        tokio_tungstenite::client_async_with_config(req, conn, Some(cfg))
            .await?
            .0,
    )
}
async fn relay(mut browser: WebSocket, peer: &Peer) {
    let Ok(Some(Ok(Message::Text(pass)))) = timeout(SHORT, browser.recv()).await else {
        return;
    };
    if pass.len() > 256 {
        return;
    }
    let Ok(Ok(mut remote)) = timeout(SHORT, target(peer)).await else {
        close(&mut browser, 4410).await;
        return;
    };
    if !matches!(
        timeout(SHORT, remote.send(Remote::text(pass.to_string()))).await,
        Ok(Ok(()))
    ) {
        return;
    }
    drop(pass);
    loop {
        tokio::select! {
            msg=browser.recv()=>{
                let out=match msg{
                    Some(Ok(Message::Binary(b)))=>Remote::Binary(b),
                    Some(Ok(Message::Text(s)))=>Remote::text(s.to_string()),
                    Some(Ok(Message::Ping(_)|Message::Pong(_)))=>continue,
                    _=>break
                };
                if !matches!(timeout(SHORT,remote.send(out)).await,Ok(Ok(()))){break}
            }
            msg=remote.next()=>{
                let out=match msg{
                    Some(Ok(Remote::Binary(b)))=>Message::Binary(b),
                    Some(Ok(Remote::Text(s)))=>Message::Text(s.to_string().into()),
                    Some(Ok(Remote::Ping(_)|Remote::Pong(_)))=>continue,
                    Some(Ok(Remote::Close(Some(f))))=>{close(&mut browser,f.code.into()).await;break}
                    _=>break
                };
                if !matches!(timeout(SHORT,browser.send(out)).await,Ok(Ok(()))){break}
            }
        }
    }
}

async fn protect(req: Request<Body>, next: Next) -> Response {
    let h = req.headers();
    let Some(host) = h.get(HOST).and_then(|v| v.to_str().ok()) else {
        return Status::FORBIDDEN.into_response();
    };
    if host.is_empty()
        || host.len() > 255
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".:-[]".contains(&b))
    {
        return Status::FORBIDDEN.into_response();
    }
    let csp = format!(
        "default-src 'self'; connect-src 'self' wss://{host}; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; style-src 'self' 'unsafe-inline'; object-src 'none'"
    );
    let origin = h.get(ORIGIN);
    if (origin.is_some()
        || req.method() != "GET"
        || matches!(req.uri().path(), "/bridge" | "/terminal"))
        && (h.get_all(ORIGIN).iter().count() != 1
            || origin.and_then(|v| v.to_str().ok()) != Some(format!("https://{host}").as_str()))
    {
        return Status::FORBIDDEN.into_response();
    }
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    headers.insert(CACHE_CONTROL, "no-store".parse().unwrap());
    headers.insert(X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    headers.insert(REFERRER_POLICY, "no-referrer".parse().unwrap());
    headers.insert(CONTENT_SECURITY_POLICY, csp.parse().unwrap());
    res
}
fn routes(app: App) -> Router {
    macro_rules! file {
        ($f:literal,$mime:literal) => {
            get(|| async {
                (
                    [(CONTENT_TYPE, $mime)],
                    include_str!(concat!("../web/", $f)),
                )
            })
        };
    }
    Router::new()
        .route("/", file!("index.html", "text/html; charset=utf-8"))
        .route("/app.js", file!("app.js", "text/javascript; charset=utf-8"))
        .route("/style.css", file!("style.css", "text/css"))
        .route("/vendor/xterm.css", file!("vendor/xterm.css", "text/css"))
        .route(
            "/vendor/xterm.js",
            file!("vendor/xterm.js", "text/javascript; charset=utf-8"),
        )
        .route(
            "/vendor/addon-fit.js",
            file!("vendor/addon-fit.js", "text/javascript"),
        )
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route(
            "/settings",
            get(settings::get_settings).post(settings::update),
        )
        .route(
            "/settings.js",
            file!("settings.js", "text/javascript; charset=utf-8"),
        )
        .route("/terminal", get(terminal))
        .route("/bridge", get(bridge))
        .layer(DefaultBodyLimit::max(2048))
        .layer(middleware::from_fn(protect))
        .with_state(app)
}
pub async fn serve(
    profile: Profile,
    file: PathBuf,
    pin: String,
    tls: TlsAcceptor,
    address: SocketAddr,
) -> Result<()> {
    let listener = TcpListener::bind(address).await?;
    let app = Service::new(profile, file, pin, listener.local_addr()?)?;
    let router = routes(app.clone());
    println!(
        "浏览器入口 https://{}/  ·  Ctrl+C 停止",
        listener.local_addr()?
    );
    let clients = Arc::new(Semaphore::new(64));
    let stop = crate::shutdown();
    tokio::pin!(stop);
    loop {
        let (conn, _) = tokio::select! {_= &mut stop=>break,r=listener.accept()=>r?};
        let Ok(permit) = clients.clone().try_acquire_owned() else {
            continue;
        };
        let tls = tls.clone();
        let service = TowerToHyperService::new(router.clone());
        tokio::spawn(async move {
            let _guard = permit;
            let _ = conn.set_nodelay(true);
            let Ok(Ok(stream)) = timeout(SHORT, tls.accept(conn)).await else {
                return;
            };
            let mut http = Builder::new(hyper_util::rt::TokioExecutor::new());
            http.http1()
                .timer(TokioTimer::new())
                .header_read_timeout(SHORT)
                .max_buf_size(16384);
            let _ = timeout(
                Duration::from_secs(60),
                http.serve_connection_with_upgrades(TokioIo::new(stream), service),
            )
            .await;
        });
    }
    app.closing.cancel();
    let _ = timeout(
        Duration::from_secs(3),
        app.slots.clone().acquire_many_owned(4),
    )
    .await;
    Ok(())
}
