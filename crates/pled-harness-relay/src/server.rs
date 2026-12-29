//! HTTP surface: the relay upgrade, the health probe and the landing page.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use tokio::net::TcpListener;

use crate::alive::{self, AliveCounter};
use crate::config::{Config, MAX_PAYLOAD};
use crate::download::{self, Downloads};
use crate::github::{self, GitHubStats};
use crate::hub::{CLOSE_HOST_ALREADY_CONNECTED, Hub, Refuse, Role, close_message};
use crate::latest;
use crate::proxy::forwarded_for;
use crate::reports::{self, Reports};
use crate::telemetry::{self, Telemetry};
use crate::{conn, landing};

/// HTTP header carrying the host's room-ownership token on WebSocket upgrade.
const HOST_TOKEN_HEADER: &str = "x-pled-host-token";
const HOST_TOKEN_MAX_BYTES: usize = 128;

/// A room id is the hex of a 128-bit value, lowercase, fixed length.
pub const ROOM_ID_LEN: usize = 32;

/// How long shutdown waits for connections to finish their close handshake.
const DRAIN_GRACE: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub(crate) struct App {
    hub: Arc<Hub>,
    pub(crate) cfg: Arc<Config>,
    pub(crate) downloads: Option<Arc<Downloads>>,
    pub(crate) telemetry: Option<Arc<Telemetry>>,
    pub(crate) alive: Option<Arc<AliveCounter>>,
    pub(crate) reports: Option<Arc<Reports>>,
    pub(crate) github: Option<Arc<GitHubStats>>,
}

pub fn valid_room(id: &str) -> bool {
    id.len() == ROOM_ID_LEN && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn router(app: App) -> Router {
    let mut router =
        Router::new()
            .route(
                "/",
                get(|State(app): State<App>| async move {
                    landing::page(app.downloads.as_deref()).await
                }),
            )
            .route("/healthz", get(|| async { "ok\n" }))
            .route("/v1/relay", get(relay));
    if app.downloads.is_some() {
        router = router
            .route("/download/nightly/", get(download::listing_nightly))
            .route(
                "/download/nightly/latest/{kind}",
                get(latest::latest_nightly),
            )
            .route("/download/nightly/{name}", get(download::file_nightly))
            .route("/download/{name}", get(download::file))
            .route("/download/", get(download::listing))
            .route("/download/latest/{kind}", get(latest::latest))
            .route("/downloads.json", get(download::listing))
            .route("/install.sh", get(download::install_script))
            .route("/install.ps1", get(download::install_script_ps));
    }
    if app.github.is_some() {
        router = router.route("/v1/github", get(github::get_github));
    }
    if app.telemetry.is_some() {
        router = router
            .route(
                "/v1/telemetry/{id}",
                post(telemetry::post_report)
                    .get(telemetry::list_json)
                    .delete(telemetry::delete_json),
            )
            .route("/telemetry/{id}", get(telemetry::show_page))
            .route("/telemetry/{id}/delete", post(telemetry::delete_form))
            .route("/v1/alive", post(alive::post_alive).get(alive::get_alive))
            .route("/v1/alive.svg", get(alive::get_alive_svg))
            .route("/v1/alive/badge", get(alive::get_alive_badge))
            .route("/v1/bugreport", post(reports::post_bug_report))
            .route("/v1/feedback", post(reports::post_feedback));
    }
    router.with_state(app)
}

/// Serves on `listener` until `shutdown` resolves, then closes every connection with 1001 and
/// waits (briefly) for them to finish.
pub async fn serve(
    listener: TcpListener,
    cfg: Config,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> io::Result<()> {
    let cfg = Arc::new(cfg);
    let hub = Hub::new(Arc::clone(&cfg));
    let downloads = cfg
        .downloads_dir
        .clone()
        .map(|dir| Arc::new(Downloads::new(dir, cfg.max_conns_per_ip)));
    let telemetry = cfg.telemetry_dir.clone().map(|dir| {
        let t = Arc::new(Telemetry::new(dir));
        t.spawn_sweeper(hub.shutdown.clone());
        t
    });
    let alive = cfg.telemetry_dir.clone().map(|dir| {
        let a = Arc::new(AliveCounter::new(dir));
        a.spawn_snapshots(hub.shutdown.clone());
        a
    });
    let reports = cfg
        .telemetry_dir
        .clone()
        .map(|dir| Arc::new(Reports::new(dir)));
    let github = GitHubStats::new(cfg.github_repo.clone(), cfg.github_token.clone()).map(Arc::new);
    let app = router(App {
        hub: Arc::clone(&hub),
        cfg,
        downloads,
        telemetry,
        alive: alive.clone(),
        reports,
        github,
    });
    let stop = hub.shutdown.clone();
    let result = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown.await;
        stop.cancel();
    })
    .await;
    // Upgraded sockets are no longer HTTP connections as far as hyper is concerned.
    let _ = tokio::time::timeout(DRAIN_GRACE, hub.drained()).await;
    if let Some(alive) = alive {
        alive.save().await;
    }
    result
}

async fn relay(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> Response {
    let role = match q.get("role").map(String::as_str) {
        Some("host") => Role::Host,
        Some("device") => Role::Device,
        _ => return (StatusCode::BAD_REQUEST, "role must be host or device\n").into_response(),
    };
    let Some(room) = q.get("room").filter(|r| valid_room(r)) else {
        return (
            StatusCode::BAD_REQUEST,
            "room must be 32 lowercase hex characters\n",
        )
            .into_response();
    };
    let host_token_digest = if role == Role::Host {
        match headers.get(HOST_TOKEN_HEADER) {
            Some(value) => {
                let raw = value.as_bytes();
                if raw.is_empty() || raw.len() > HOST_TOKEN_MAX_BYTES || value.to_str().is_err() {
                    return (StatusCode::BAD_REQUEST, "invalid host auth token\n").into_response();
                }
                use blake2::{Blake2s256, Digest};
                let digest: [u8; 32] = Blake2s256::digest(raw).into();
                Some(digest)
            }
            None => None,
        }
    } else {
        None
    };
    let forwarded = forwarded_for(&headers);
    let ip = app.cfg.trusted_proxies.client_ip(peer.ip(), forwarded);
    let joined = match app.hub.join(role, room, ip, host_token_digest) {
        Ok(j) => j,
        Err(Refuse::HostAlreadyConnected) => {
            return ws
                .max_message_size(app.cfg.max_frame.min(MAX_PAYLOAD) + crate::wire::DATA_HEADER)
                .max_frame_size(app.cfg.max_frame.min(MAX_PAYLOAD) + crate::wire::DATA_HEADER)
                .on_upgrade(|mut socket| async move {
                    let _ = socket
                        .send(close_message(
                            CLOSE_HOST_ALREADY_CONNECTED,
                            "host already connected",
                        ))
                        .await;
                });
        }
        Err(refuse) => {
            let status = match refuse {
                Refuse::NoRoom => StatusCode::NOT_FOUND,
                Refuse::IpLimit => StatusCode::TOO_MANY_REQUESTS,
                Refuse::RoomFull | Refuse::RoomsFull | Refuse::ShuttingDown => {
                    StatusCode::SERVICE_UNAVAILABLE
                }
                Refuse::HostAlreadyConnected => unreachable!("handled above"),
            };
            return (status, format!("{refuse}\n")).into_response();
        }
    };
    log::debug!("{role:?} joined room {}", short(room));
    let shutdown = app.hub.shutdown.clone();
    let cfg = Arc::clone(&app.cfg);
    let max_frame = app.cfg.max_frame.min(MAX_PAYLOAD);
    // `joined` is dropped (freeing its seat) if the upgrade never completes.
    ws.max_message_size(max_frame + crate::wire::DATA_HEADER)
        .max_frame_size(max_frame + crate::wire::DATA_HEADER)
        .on_upgrade(move |socket| conn::run(socket, joined, shutdown, cfg))
}

/// A room id prefix for logs; never the whole id.
fn short(room: &str) -> &str {
    &room[..8.min(room.len())]
}
