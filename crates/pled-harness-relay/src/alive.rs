//! The active-installs counter: `POST /v1/alive` notes "this install is active", `GET /v1/alive`
//! says how many were seen in the last 24 hours. Only with `--telemetry-dir`, like telemetry.
//!
//! What is kept: one random token (new every UTC day on the sender's side, so days cannot be
//! linked) and the time it was last seen. No address, no header, no user agent is stored, and
//! nothing about a token is logged. Memory: at most [`MAX_TOKENS`] entries (24 bytes of data
//! each); a new token past the cap is refused (503) until old ones expire. Nothing runs per
//! request beyond one hash insert; expired entries are dropped lazily when the table is full
//! and when the count is recomputed (at most once a minute). A snapshot file, `alive.bin` in
//! the telemetry directory, lets the count survive a restart: it is rewritten every few
//! minutes while something changed and on shutdown.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use pled_harness_telemetry_wire::{
    Alive as AliveBody, AliveCount, MAX_ALIVE_BYTES, valid_alive_token,
};
use tokio_util::sync::CancellationToken;

use crate::post_limit::PostLimit;
use crate::server::App;
use crate::telemetry::{is_json, unix_now};

/// Tokens held at once.
pub(crate) const MAX_TOKENS: usize = 1_000_000;
/// A token not seen for this long no longer counts.
pub(crate) const TTL_SECS: u64 = 24 * 3600;
/// The count is recomputed (and expired tokens dropped) at most this often.
const COUNT_CACHE_SECS: u64 = 60;
/// A client address may post this often per hour; a daemon posts once an hour at most, so
/// this leaves room for a whole office behind one address.
const POSTS_PER_HOUR: u32 = 120;
const SNAPSHOT_EVERY: Duration = Duration::from_secs(5 * 60);
const SNAPSHOT_FILE: &str = "alive.bin";
/// One snapshot record: the token (u128) and its last-seen unix time (u64), big endian.
const RECORD: usize = 24;

/// The token table; every time-dependent method takes `now` (unix seconds).
#[derive(Default)]
pub(crate) struct Table {
    seen: HashMap<u128, u64>,
    dirty: bool,
    /// When the count was last computed, and what it was.
    counted: Option<(u64, u64)>,
}

/// The table is full of unexpired tokens.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Full;

impl Table {
    fn prune(&mut self, now: u64) {
        let before = self.seen.len();
        self.seen
            .retain(|_, last| now.saturating_sub(*last) < TTL_SECS);
        self.dirty |= self.seen.len() != before;
    }

    pub(crate) fn record(&mut self, token: u128, now: u64) -> Result<(), Full> {
        if self.seen.len() >= MAX_TOKENS && !self.seen.contains_key(&token) {
            self.prune(now);
            if self.seen.len() >= MAX_TOKENS {
                return Err(Full);
            }
        }
        self.seen.insert(token, now);
        self.dirty = true;
        Ok(())
    }

    /// Tokens seen in the last 24 hours; recomputed at most once per [`COUNT_CACHE_SECS`].
    pub(crate) fn count(&mut self, now: u64) -> u64 {
        if let Some((at, count)) = self.counted
            && now.saturating_sub(at) < COUNT_CACHE_SECS
        {
            return count;
        }
        self.prune(now);
        let count = self.seen.len() as u64;
        self.counted = Some((now, count));
        count
    }

    /// The snapshot bytes of the live tokens, or `None` when nothing changed since the last one.
    fn take_snapshot(&mut self, now: u64) -> Option<Vec<u8>> {
        if !self.dirty {
            return None;
        }
        self.prune(now);
        self.dirty = false;
        let mut out = Vec::with_capacity(self.seen.len() * RECORD);
        for (token, last) in &self.seen {
            out.extend_from_slice(&token.to_be_bytes());
            out.extend_from_slice(&last.to_be_bytes());
        }
        Some(out)
    }

    /// A table from snapshot bytes: expired records are skipped, the cap holds, and a
    /// truncated tail is ignored.
    pub(crate) fn from_snapshot(bytes: &[u8], now: u64) -> Self {
        let mut table = Self::default();
        for rec in bytes.as_chunks::<RECORD>().0 {
            let (Ok(token), Ok(last)) = (rec[..16].try_into(), rec[16..].try_into()) else {
                continue;
            };
            let last = u64::from_be_bytes(last);
            if now.saturating_sub(last) < TTL_SECS && table.seen.len() < MAX_TOKENS {
                table.seen.insert(u128::from_be_bytes(token), last);
            }
        }
        table
    }
}

pub(crate) struct AliveCounter {
    table: Mutex<Table>,
    path: PathBuf,
    limit: PostLimit,
}

impl AliveCounter {
    /// Loads the snapshot in `dir` (a missing or oversized one starts empty).
    pub(crate) fn new(dir: PathBuf) -> Self {
        let path = dir.join(SNAPSHOT_FILE);
        let table = match std::fs::metadata(&path) {
            Ok(meta) if meta.len() <= (MAX_TOKENS * RECORD) as u64 => std::fs::read(&path)
                .map(|bytes| Table::from_snapshot(&bytes, unix_now()))
                .unwrap_or_else(|e| {
                    log::warn!("alive snapshot unreadable: {e}");
                    Table::default()
                }),
            _ => Table::default(),
        };
        Self {
            table: Mutex::new(table),
            path,
            limit: PostLimit::new(POSTS_PER_HOUR),
        }
    }

    fn table(&self) -> std::sync::MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Writes the snapshot when something changed; a failed write is retried next time.
    pub(crate) async fn save(&self) {
        let Some(bytes) = self.table().take_snapshot(unix_now()) else {
            return;
        };
        let tmp = self.path.with_extension("tmp");
        let written = async {
            if let Some(dir) = self.path.parent() {
                tokio::fs::create_dir_all(dir).await?;
            }
            tokio::fs::write(&tmp, &bytes).await?;
            tokio::fs::rename(&tmp, &self.path).await
        }
        .await;
        if let Err(e) = written {
            log::warn!("alive snapshot not written: {e}");
            self.table().dirty = true;
        }
    }

    /// Saves every few minutes while something changed, until `stop`. The final save is the
    /// caller's, after the server drained.
    pub(crate) fn spawn_snapshots(self: &std::sync::Arc<Self>, stop: CancellationToken) {
        let this = std::sync::Arc::clone(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval_at(
                tokio::time::Instant::now() + SNAPSHOT_EVERY,
                SNAPSHOT_EVERY,
            );
            loop {
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = tick.tick() => this.save().await,
                }
            }
        });
    }
}

fn text(status: StatusCode, msg: &'static str) -> Response {
    (status, msg).into_response()
}

pub(crate) async fn post_alive(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let Some(alive) = &app.alive else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let forwarded = crate::proxy::forwarded_for(&headers);
    let ip = app.cfg.trusted_proxies.client_ip(peer.ip(), forwarded);
    if !alive.limit.allow(ip, Instant::now()) {
        return text(StatusCode::TOO_MANY_REQUESTS, "too many requests\n");
    }
    if !is_json(&headers) {
        return text(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "content type must be application/json\n",
        );
    }
    let Ok(bytes) = axum::body::to_bytes(body, MAX_ALIVE_BYTES).await else {
        return text(StatusCode::PAYLOAD_TOO_LARGE, "body too large\n");
    };
    let Ok(AliveBody { token }) = serde_json::from_slice(&bytes) else {
        return text(StatusCode::UNPROCESSABLE_ENTITY, "not an alive body\n");
    };
    let token = match u128::from_str_radix(&token, 16) {
        Ok(t) if valid_alive_token(&token) => t,
        _ => {
            return text(
                StatusCode::BAD_REQUEST,
                "token must be 32 lowercase hex characters\n",
            );
        }
    };
    match alive.table().record(token, unix_now()) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(Full) => text(StatusCode::SERVICE_UNAVAILABLE, "counter is full\n"),
    }
}

pub(crate) async fn get_alive(State(app): State<App>) -> Response {
    let Some(alive) = &app.alive else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let count = alive.table().count(unix_now());
    let body = serde_json::to_vec(&AliveCount { count }).unwrap_or_default();
    (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "public, max-age=60"),
        ],
        body,
    )
        .into_response()
}

/// Renders a crisp flat shields-style SVG badge (`online | N`).
pub(crate) fn render_alive_svg(count: u64) -> String {
    let label = "online";
    let value = format!("{count}");
    let label_w: u32 = 48;
    let value_w: u32 = ((value.len() as u32) * 7 + 14).max(28);
    let total_w = label_w + value_w;
    let label_x = (label_w as f32) / 2.0;
    let value_x = (label_w as f32) + (value_w as f32) / 2.0;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{total_w}\" height=\"20\" role=\"img\" aria-label=\"{label}: {value}\">\
<title>{label}: {value}</title>\
<linearGradient id=\"s\" x2=\"0\" y2=\"100%\"><stop offset=\"0\" stop-color=\"#bbb\" stop-opacity=\".1\"/><stop offset=\"1\" stop-opacity=\".1\"/></linearGradient>\
<clipPath id=\"r\"><rect width=\"{total_w}\" height=\"20\" rx=\"3\" fill=\"#fff\"/></clipPath>\
<g clip-path=\"url(#r)\"><rect width=\"{label_w}\" height=\"20\" fill=\"#3f3f46\"/><rect x=\"{label_w}\" width=\"{value_w}\" height=\"20\" fill=\"#5d8a3c\"/><rect width=\"{total_w}\" height=\"20\" fill=\"url(#s)\"/></g>\
<g fill=\"#fff\" text-anchor=\"middle\" font-family=\"Verdana,Geneva,DejaVu Sans,sans-serif\" text-rendering=\"geometricPrecision\" font-size=\"11\">\
<text x=\"{label_x}\" y=\"14\" fill=\"#010101\" fill-opacity=\".3\">{label}</text><text x=\"{label_x}\" y=\"13\">{label}</text>\
<text x=\"{value_x}\" y=\"14\" fill=\"#010101\" fill-opacity=\".3\">{value}</text><text x=\"{value_x}\" y=\"13\">{value}</text>\
</g></svg>"
    )
}

pub(crate) async fn get_alive_svg(State(app): State<App>) -> Response {
    let Some(alive) = &app.alive else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let count = alive.table().count(unix_now());
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=60"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'"),
        ],
        render_alive_svg(count),
    )
        .into_response()
}

pub(crate) async fn get_alive_badge(State(app): State<App>) -> Response {
    let Some(alive) = &app.alive else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let count = alive.table().count(unix_now());
    let body = serde_json::json!({
        "schemaVersion": 1,
        "label": "online",
        "message": count.to_string(),
        "color": "brightgreen",
    });
    (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "public, max-age=60"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        serde_json::to_vec(&body).unwrap_or_default(),
    )
        .into_response()
}

#[cfg(test)]
#[path = "alive_tests.rs"]
mod alive_tests;

#[cfg(test)]
mod badge_tests {
    use super::*;

    #[test]
    fn alive_svg_contains_label_and_count() {
        let svg = render_alive_svg(128);
        assert!(svg.starts_with("<svg "));
        assert!(svg.contains("online"));
        assert!(svg.contains("128"));
        assert!(svg.ends_with("</svg>"));
    }
}
