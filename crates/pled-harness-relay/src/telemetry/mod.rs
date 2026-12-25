//! Opt-in anonymous telemetry: stores the reports Pled Harness sends (`pled-harness-telemetry-wire`), shows
//! them to whoever holds the id and deletes them on request. Only with `--telemetry-dir`; without
//! it none of these routes exist. The relay stores no address with a report and never logs an
//! id: the log carries counters only.
//!
//! - `POST /v1/telemetry/{id}` stores a report (204); `GET` lists them as JSON; `DELETE` removes all.
//! - `GET /telemetry/{id}` is the HTML page; `POST /telemetry/{id}/delete` is its delete form.
//!   A well-formed id with nothing stored and a stored one answer alike in status (200), so the
//!   status never says whether an id exists; a malformed id is 404.

mod page;
mod store;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use pled_harness_telemetry_wire::{MAX_REPORT_BYTES, Report, valid_id};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::post_limit::PostLimit;
use crate::product::Product;
use crate::server::App;
use crate::site;
use store::{Store, Stored};

/// POSTs per client address and hour.
const POSTS_PER_WINDOW: u32 = 30;
/// GET/DELETE requests per client address and hour.
const READ_DELETE_PER_WINDOW: u32 = 300;
/// The retention sweep runs at startup and then this often.
const SWEEP_EVERY: Duration = Duration::from_secs(24 * 3600);

/// Same as the landing's policy, except that the page's own delete form may submit.
const CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; \
                   form-action 'self'; frame-ancestors 'none'";
/// Private data: never cached.
const NO_STORE: &str = "no-store";

pub(crate) struct Telemetry {
    store: Store,
    limit: PostLimit,
    read_delete_limit: PostLimit,
}

impl Telemetry {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self {
            store: Store::new(dir),
            limit: PostLimit::new(POSTS_PER_WINDOW),
            read_delete_limit: PostLimit::new(READ_DELETE_PER_WINDOW),
        }
    }

    /// Prunes at startup and daily until `stop`.
    pub(crate) fn spawn_sweeper(self: &std::sync::Arc<Self>, stop: CancellationToken) {
        let this = std::sync::Arc::clone(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(SWEEP_EVERY);
            loop {
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = tick.tick() => {}
                }
                match this.store.sweep(unix_now()).await {
                    Ok(s) => log::info!(
                        "telemetry sweep: {} files, {} reports dropped, {} files removed",
                        s.files,
                        s.lines_dropped,
                        s.files_removed
                    ),
                    Err(e) => log::warn!("telemetry sweep failed: {e}"),
                }
            }
        });
    }
}

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Whether the request says its body is `application/json`.
pub(crate) fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
}

fn text(status: StatusCode, msg: &'static str) -> Response {
    (status, msg).into_response()
}

fn internal(what: &str, e: &std::io::Error) -> Response {
    if e.kind() == std::io::ErrorKind::StorageFull {
        return text(StatusCode::SERVICE_UNAVAILABLE, "telemetry store full\n");
    }
    // No id here: the log must not tie one to anything.
    log::warn!("telemetry {what}: {e}");
    text(StatusCode::INTERNAL_SERVER_ERROR, "storage error\n")
}

fn check_read_delete_limit(
    app: &App,
    t: &Telemetry,
    peer: SocketAddr,
    headers: &HeaderMap,
) -> bool {
    let forwarded = crate::proxy::forwarded_for(headers);
    let ip = app.cfg.trusted_proxies.client_ip(peer.ip(), forwarded);
    t.read_delete_limit.allow(ip, Instant::now())
}

pub(crate) async fn post_report(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let Some(t) = &app.telemetry else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let forwarded = crate::proxy::forwarded_for(&headers);
    let ip = app.cfg.trusted_proxies.client_ip(peer.ip(), forwarded);
    if !t.limit.allow(ip, Instant::now()) {
        return text(StatusCode::TOO_MANY_REQUESTS, "too many reports\n");
    }
    if !valid_id(&id) {
        return text(
            StatusCode::BAD_REQUEST,
            "id must be 64 lowercase hex characters\n",
        );
    }
    if !is_json(&headers) {
        return text(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "content type must be application/json\n",
        );
    }
    let Ok(bytes) = axum::body::to_bytes(body, MAX_REPORT_BYTES).await else {
        return text(StatusCode::PAYLOAD_TOO_LARGE, "report too large\n");
    };
    let report: Report = match serde_json::from_slice(&bytes) {
        Ok(r) => r,
        Err(_) => return text(StatusCode::UNPROCESSABLE_ENTITY, "not a telemetry report\n"),
    };
    if report.check().is_err() {
        return text(
            StatusCode::UNPROCESSABLE_ENTITY,
            "report breaks the schema limits\n",
        );
    }
    match t
        .store
        .append(&id, unix_now(), Product::from_headers(&headers), &report)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal("store", &e),
    }
}

#[derive(Serialize)]
struct Listed {
    reports: Vec<Stored>,
}

pub(crate) async fn list_json(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(t) = &app.telemetry else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !check_read_delete_limit(&app, t, peer, &headers) {
        return text(StatusCode::TOO_MANY_REQUESTS, "too many requests\n");
    }
    if !valid_id(&id) {
        return text(
            StatusCode::BAD_REQUEST,
            "id must be 64 lowercase hex characters\n",
        );
    }
    match t.store.list(&id, unix_now()).await {
        Ok(reports) => {
            let body = serde_json::to_vec(&Listed { reports }).unwrap_or_default();
            (
                [
                    (header::CONTENT_TYPE, "application/json"),
                    (header::CACHE_CONTROL, NO_STORE),
                ],
                body,
            )
                .into_response()
        }
        Err(e) => internal("list", &e),
    }
}

pub(crate) async fn delete_json(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(t) = &app.telemetry else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !check_read_delete_limit(&app, t, peer, &headers) {
        return text(StatusCode::TOO_MANY_REQUESTS, "too many requests\n");
    }
    if !valid_id(&id) {
        return text(
            StatusCode::BAD_REQUEST,
            "id must be 64 lowercase hex characters\n",
        );
    }
    match t.store.delete(&id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => internal("delete", &e),
    }
}

pub(crate) async fn show_page(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(t) = &app.telemetry else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !check_read_delete_limit(&app, t, peer, &headers) {
        return text(StatusCode::TOO_MANY_REQUESTS, "too many requests\n");
    }
    if !valid_id(&id) {
        return site::html(
            StatusCode::NOT_FOUND,
            CSP,
            NO_STORE,
            site::fill(&page::render_bad_id()),
        );
    }
    match t.store.list(&id, unix_now()).await {
        Ok(reports) => {
            let deleted = q.get("deleted").is_some_and(|v| v == "1");
            let html = page::render(&id, &reports, deleted);
            site::html(StatusCode::OK, CSP, NO_STORE, site::fill(&html))
        }
        Err(e) => internal("page", &e),
    }
}

pub(crate) async fn delete_form(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(t) = &app.telemetry else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !check_read_delete_limit(&app, t, peer, &headers) {
        return text(StatusCode::TOO_MANY_REQUESTS, "too many requests\n");
    }
    if !valid_id(&id) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match t.store.delete(&id).await {
        Ok(()) => Redirect::to(&format!("/telemetry/{id}?deleted=1")).into_response(),
        Err(e) => internal("delete", &e),
    }
}
