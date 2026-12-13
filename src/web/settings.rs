use super::{App, HeaderMap, Json, Peer, Profile, State, Status};
use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, sync::Arc};
use tokio_util::sync::CancellationToken;

pub(super) struct Live {
    pub profile: Arc<Profile>,
    pub revision: u64,
    pub credentials: CancellationToken,
    pub routes: Vec<CancellationToken>,
}
impl Live {
    pub fn new(profile: Profile) -> Self {
        Self {
            revision: 1,
            credentials: CancellationToken::new(),
            routes: (0..profile.peers.len())
                .map(|_| CancellationToken::new())
                .collect(),
            profile: Arc::new(profile),
        }
    }
}

// Only public fields cross the HTTP boundary, even after a successful login.
#[derive(Serialize)]
pub(super) struct View {
    instance: String,
    revision: u64,
    name: String,
    listen: SocketAddr,
    pin: String,
    peers: Vec<Peer>,
}
fn view(app: &App, live: &Live) -> View {
    View {
        instance: app.instance.clone(),
        revision: live.revision,
        name: live.profile.name.clone(),
        listen: app.listen,
        pin: app.tls.read().unwrap().1.clone(),
        peers: live.profile.peers.clone(),
    }
}
pub(super) async fn get_settings(
    State(app): State<App>,
    h: HeaderMap,
) -> Result<Json<View>, Status> {
    let live = app.live.read().await;
    app.session(&h)?;
    Ok(Json(view(&app, &live)))
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Change {
    Rename { name: String },
    Add { peer: Peer },
    Edit { index: usize, peer: Peer },
    Remove { index: usize },
    Password { new_password: String },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    instance: String,
    revision: u64,
    change: Change,
    current_password: Option<String>,
}

pub(super) async fn update(
    State(app): State<App>,
    h: HeaderMap,
    body: Result<Json<Update>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<View>, Status> {
    app.session(&h)?;
    let Json(Update {
        instance,
        revision,
        change,
        current_password,
    }) = body.map_err(|e| e.status())?;
    let mut next = {
        let live = app.live.read().await;
        if app.instance != instance || revision != live.revision {
            return Err(Status::CONFLICT);
        }
        (*live.profile).clone()
    };
    if !matches!(change, Change::Rename { .. }) {
        app.authenticate(current_password.unwrap_or_default())
            .await
            .map_err(|s| {
                if s == Status::UNAUTHORIZED {
                    Status::FORBIDDEN
                } else {
                    s
                }
            })?;
    }
    // Keep hashing and disk I/O off the HTTP workers. Finish a started commit
    // even if the browser disconnects before receiving the response.
    tokio::task::spawn_blocking(move || {
        match &change {
            Change::Rename { name } => next.name = name.trim().to_owned(),
            Change::Add { peer } => next.peers.push(peer.clone()),
            Change::Edit { index, peer } => {
                *next.peers.get_mut(*index).ok_or(Status::BAD_REQUEST)? = peer.clone()
            }
            Change::Remove { index } => {
                if *index >= next.peers.len() {
                    return Err(Status::BAD_REQUEST);
                }
                next.peers.remove(*index);
            }
            Change::Password { new_password } => next
                .set_password(new_password)
                .map_err(|_| Status::BAD_REQUEST)?,
        }
        for peer in &mut next.peers {
            peer.pin.make_ascii_lowercase();
        }
        next.validate().map_err(|_| Status::BAD_REQUEST)?;
        let mut live = app.live.blocking_write();
        app.session(&h)?;
        if revision != live.revision
            || Profile::read(&app.file).as_ref().ok() != Some(live.profile.as_ref())
        {
            return Err(Status::CONFLICT);
        }
        next.save(&app.file)
            .map_err(|_| Status::INTERNAL_SERVER_ERROR)?;
        match change {
            Change::Password { .. } => {
                let mut auth = app.auth.lock().unwrap();
                live.credentials.cancel();
                live.credentials = CancellationToken::new();
                for (_, (_, token)) in auth.active.drain() {
                    token.cancel();
                }
            }
            Change::Remove { index } => live.routes.remove(index).cancel(),
            Change::Edit { index, .. } => {
                live.routes[index].cancel();
                live.routes[index] = CancellationToken::new();
            }
            Change::Add { .. } => live.routes.push(CancellationToken::new()),
            Change::Rename { .. } => {}
        }
        live.profile = Arc::new(next);
        live.revision += 1;
        Ok(Json(view(&app, &live)))
    })
    .await
    .map_err(|_| Status::INTERNAL_SERVER_ERROR)?
}
