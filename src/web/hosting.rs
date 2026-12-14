use super::*;
use crate::config::write;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Init {
    code: String,
    name: String,
    password: String,
}
pub(super) async fn onboarding(State(app): State<App>) -> Json<serde_json::Value> {
    let live = app.live.read().await;
    let pending = app.setup.lock().unwrap().is_some();
    Json(serde_json::json!({"pending":pending,"name":if pending{&live.profile.name}else{""}}))
}
pub(super) async fn initialize(
    State(app): State<App>,
    body: Result<Json<Init>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, Status> {
    let Json(req) = body.map_err(|e| e.status())?;
    {
        let guard = app.setup.lock().unwrap();
        let (code, now) = guard.as_ref().ok_or(Status::CONFLICT)?;
        if code != &req.code || now.elapsed() > Duration::from_secs(900) {
            return Err(Status::FORBIDDEN);
        }
    }
    let mut live = app.live.write().await;
    if app.setup.lock().unwrap().is_none() {
        return Err(Status::CONFLICT);
    }
    let pass = req.password.clone();
    let p = tokio::task::spawn_blocking(move || {
        let mut p = Profile::pending(req.name.trim().to_owned())?;
        p.set_password(&pass)?;
        Ok::<_, anyhow::Error>(p)
    })
    .await
    .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
    .map_err(|_| Status::BAD_REQUEST)?;
    write(&app.file, &serde_json::to_vec_pretty(&p).unwrap(), false)
        .map_err(|_| Status::CONFLICT)?;
    *app.setup.lock().unwrap() = None;
    live.profile = Arc::new(p);
    live.revision += 1;
    drop(live);
    login(
        State(app),
        Json(Password {
            password: req.password,
        }),
    )
    .await
}

#[derive(Default)]
pub(super) struct Access {
    extra: Option<(SocketAddr, CancellationToken)>,
    warning: bool,
    revision: u64,
}
impl Access {
    async fn view(&self, app: &App) -> Json<serde_json::Value> {
        let startup = if !app.standard {
            crate::startup::State::unavailable(
                "自启仅适用于默认配置目录、默认主入口和内置证书管理。",
            )
        } else {
            crate::startup::status(true, None)
                .await
                .unwrap_or_else(|_| {
                    crate::startup::State::unavailable(
                        "无法读取系统启动项。请检查运行账户、安装位置及系统服务。",
                    )
                })
        };
        Json(
            serde_json::json!({"instance":app.instance,"revision":self.revision,"extra":self.extra.as_ref().map(|v|v.0),
            "startup":startup,"warning":self.warning,"external":app.external,"elevated":app.elevated,
            "listen":app.listen,"pin":app.tls.read().unwrap().1 }),
        )
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    instance: String,
    revision: u64,
    password: String,
    change: Operation,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    Listen { address: Option<SocketAddr> },
    Generate { ip: Option<std::net::IpAddr> },
    Import { cert: String, key: String },
    Startup { enabled: bool },
    Shutdown,
}
type Output = Result<Json<serde_json::Value>, Status>;
pub(super) async fn get(State(app): State<App>, h: HeaderMap) -> Output {
    app.session(&h)?;
    Ok(app.access.lock().await.view(&app).await)
}

async fn bind(app: &App, addr: SocketAddr) -> Result<TcpListener, Status> {
    if addr.port() == 0 || addr.ip().is_multicast() || (app.elevated && !addr.ip().is_loopback()) {
        return Err(Status::BAD_REQUEST);
    }
    TcpListener::bind(addr).await.map_err(|_| Status::CONFLICT)
}
pub(super) async fn restore(app: &App) {
    let path = app.file.with_file_name("web-access.json");
    if !path.exists() {
        return;
    }
    let mut access = app.access.lock().await;
    access.warning = true;
    if !path.metadata().is_ok_and(|m| m.len() <= 256) {
        return;
    }
    if let Ok(data) = std::fs::read(path)
        && let Ok(addr) = serde_json::from_slice::<Option<SocketAddr>>(&data)
    {
        if let Some(addr) = addr {
            let Ok(listener) = bind(app, addr).await else {
                return;
            };
            let token = app.closing.child_token();
            spawn_listener(app, listener, token.clone());
            access.extra = Some((addr, token));
        }
        access.warning = false;
    }
}
pub(super) async fn update(
    State(app): State<App>,
    h: HeaderMap,
    body: Result<Json<Update>, axum::extract::rejection::JsonRejection>,
) -> Output {
    app.session(&h)?;
    let Json(req) = body.map_err(|e| e.status())?;
    app.confirm(&h, req.password).await?;
    let mut access = app.access.lock().await;
    app.session(&h)?;
    if req.instance != app.instance || req.revision != access.revision {
        return Err(Status::CONFLICT);
    }
    match req.change {
        Operation::Listen { address } => {
            if address.is_some() && address == access.extra.as_ref().map(|v| v.0) {
                return Ok(access.view(&app).await);
            }
            let pending = if let Some(a) = address {
                Some((a, bind(&app, a).await?))
            } else {
                None
            };
            write(
                &app.file.with_file_name("web-access.json"),
                &serde_json::to_vec(&address).unwrap(),
                true,
            )
            .map_err(|_| Status::INTERNAL_SERVER_ERROR)?;
            if let Some((_, token)) = access.extra.take() {
                token.cancel();
            }
            if let Some((a, l)) = pending {
                let token = app.closing.child_token();
                spawn_listener(&app, l, token.clone());
                access.extra = Some((a, token));
            }
            access.warning = false;
        }
        Operation::Startup { enabled } => {
            if !app.standard {
                return Err(Status::CONFLICT);
            }
            crate::startup::status(app.standard, Some(enabled))
                .await
                .map_err(|_| Status::SERVICE_UNAVAILABLE)?;
        }
        Operation::Shutdown => {
            let closing = app.closing.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(400)).await;
                closing.cancel();
            });
        }
        change => {
            if app.external {
                return Err(Status::CONFLICT);
            }
            let (cert, key) = match change {
                Operation::Generate { ip } => {
                    tls::generate_pem(ip.unwrap_or_else(|| app.listen.ip()))
                        .map_err(|_| Status::BAD_REQUEST)?
                }
                Operation::Import { cert, key } => (cert, key),
                _ => unreachable!(),
            };
            let pem = format!("{cert}\n{key}\n");
            let identity =
                tls::from_pem(pem.as_bytes(), pem.as_bytes()).map_err(|_| Status::BAD_REQUEST)?;
            write(
                &app.file.with_file_name("identity.pem"),
                pem.as_bytes(),
                true,
            )
            .map_err(|_| Status::INTERNAL_SERVER_ERROR)?;
            *app.tls.write().unwrap() = identity;
        }
    }
    access.revision += 1;
    Ok(access.view(&app).await)
}
