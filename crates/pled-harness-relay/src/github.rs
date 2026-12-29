//! Server-side cached GitHub repository stars counter (`GET /v1/github`).
//!
//! Fetching happens exclusively inside `pled-relay` (via `rustls` + `webpki-roots`, so static musl
//! builds inside `FROM scratch` need no system CA bundle). Browsers call only same-origin
//! `/v1/github` and never contact GitHub directly.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use tokio::sync::{Mutex, watch};

use crate::server::App;

const CACHE_TTL: Duration = Duration::from_secs(15 * 60);
const ERROR_BACKOFF: Duration = Duration::from_secs(2 * 60);
const MAX_RATE_LIMIT_BACKOFF: Duration = Duration::from_secs(15 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_RESPONSE_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, Serialize)]
pub struct GitHubPayload {
    pub stars: u64,
}

#[derive(Default)]
struct Cache {
    stars: Option<u64>,
    fetched_at: Option<Instant>,
    retry_after: Option<Instant>,
    in_flight: Option<watch::Receiver<Option<Result<u64, ()>>>>,
}

pub(crate) struct GitHubStats {
    repo: String,
    api_base: String,
    token: Option<String>,
    client: reqwest::Client,
    cache: Mutex<Cache>,
}

struct InFlightGuard {
    stats: Arc<GitHubStats>,
    done: bool,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let stats = Arc::clone(&self.stats);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let mut c = stats.cache.lock().await;
                c.in_flight = None;
                c.retry_after = Some(Instant::now() + ERROR_BACKOFF);
            });
        }
    }
}

impl GitHubStats {
    pub(crate) fn new(repo: String, token: Option<String>) -> Option<Self> {
        Self::with_api_base(repo, token, "https://api.github.com".to_string())
    }

    pub(crate) fn with_api_base(
        repo: String,
        token: Option<String>,
        api_base: String,
    ) -> Option<Self> {
        let repo = repo.trim().trim_matches('/').to_string();
        if !valid_repo(&repo) {
            return None;
        }
        let client = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .user_agent("pled-relay")
            .build()
            .ok()?;
        Some(Self {
            repo,
            api_base: api_base.trim_end_matches('/').to_string(),
            token: token
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
            client,
            cache: Mutex::new(Cache::default()),
        })
    }

    pub(crate) async fn stars(self: &Arc<Self>) -> Option<u64> {
        let now = Instant::now();
        let (cached, waiter, spawn_tx) = {
            let mut c = self.cache.lock().await;
            let fresh = c
                .fetched_at
                .is_some_and(|at| now.saturating_duration_since(at) < CACHE_TTL);
            if fresh {
                return c.stars;
            }
            let backed_off = c.retry_after.is_some_and(|until| now < until);
            if backed_off {
                return c.stars;
            }
            if let Some(rx) = &c.in_flight {
                (c.stars, Some(rx.clone()), None)
            } else {
                let (tx, rx) = watch::channel(None);
                c.in_flight = Some(rx.clone());
                (c.stars, Some(rx), Some(tx))
            }
        };

        if let Some(tx) = spawn_tx {
            let this = Arc::clone(self);
            tokio::spawn(async move {
                this.run_refresh(tx).await;
            });
        }

        // Serve stale cached value immediately while refresh runs in background.
        if let Some(stale) = cached {
            return Some(stale);
        }

        // Cold cache: wait on the detached spawned task so client disconnects never wedge `in_flight`.
        let mut rx = waiter?;
        loop {
            if let Some(result) = *rx.borrow() {
                return result.ok();
            }
            if rx.changed().await.is_err() {
                return self.cache.lock().await.stars;
            }
        }
    }

    async fn run_refresh(self: Arc<Self>, tx: watch::Sender<Option<Result<u64, ()>>>) {
        let mut guard = InFlightGuard {
            stats: Arc::clone(&self),
            done: false,
        };
        let url = format!("{}/repos/{}", self.api_base, self.repo);
        let mut req = self
            .client
            .get(url)
            .header("Accept", "application/vnd.github+json");
        if let Some(token) = &self.token {
            req = req.bearer_auth(token);
        }
        let (fetched, backoff) = match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                let body = read_capped(resp, MAX_RESPONSE_BYTES).await;
                let stars = body.and_then(|b| parse_stars(&String::from_utf8_lossy(&b)));
                (stars, ERROR_BACKOFF)
            }
            Ok(resp) => {
                let wait = rate_limit_backoff(resp.status(), resp.headers());
                log::warn!(
                    "github stars HTTP {} (backoff {}s)",
                    resp.status(),
                    wait.as_secs()
                );
                (None, wait)
            }
            Err(err) => {
                log::warn!("github stars fetch failed: {err}");
                (None, ERROR_BACKOFF)
            }
        };

        let now = Instant::now();
        let outcome = {
            let mut c = self.cache.lock().await;
            c.in_flight = None;
            guard.done = true;
            match fetched {
                Some(stars) => {
                    c.stars = Some(stars);
                    c.fetched_at = Some(now);
                    c.retry_after = None;
                    Ok(stars)
                }
                None => {
                    c.retry_after = Some(now + backoff);
                    c.stars.ok_or(())
                }
            }
        };
        let _ = tx.send(Some(outcome));
    }
}

async fn read_capped(mut resp: reqwest::Response, max_bytes: usize) -> Option<Vec<u8>> {
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return None;
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return None;
        }
        out.extend_from_slice(&chunk);
    }
    Some(out)
}

pub(crate) fn rate_limit_backoff(status: StatusCode, headers: &header::HeaderMap) -> Duration {
    if !matches!(
        status,
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
    ) {
        return ERROR_BACKOFF;
    }
    if let Some(secs) = headers
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
    {
        return Duration::from_secs(secs).clamp(ERROR_BACKOFF, MAX_RATE_LIMIT_BACKOFF);
    }
    if let Some(reset_unix) = headers
        .get("x-ratelimit-reset")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
    {
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let delta = reset_unix.saturating_sub(now_unix);
        return Duration::from_secs(delta).clamp(ERROR_BACKOFF, MAX_RATE_LIMIT_BACKOFF);
    }
    ERROR_BACKOFF
}

pub(crate) fn valid_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && !name.is_empty()
        && !name.contains('/')
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub(crate) fn parse_stars(json: &str) -> Option<u64> {
    let val: serde_json::Value = serde_json::from_str(json).ok()?;
    val.get("stargazers_count")?.as_u64()
}

pub(crate) async fn get_github(State(app): State<App>) -> Response {
    let Some(gh) = &app.github else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(stars) = gh.stars().await else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            [
                (header::CACHE_CONTROL, "no-store"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            "github stars unavailable\n",
        )
            .into_response();
    };
    let body = serde_json::to_vec(&GitHubPayload { stars }).unwrap_or_default();
    (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "public, max-age=300"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::get};

    #[test]
    fn validates_github_repo_slugs() {
        assert!(valid_repo("tridtsatx/pled"));
        assert!(valid_repo("org-name/repo_1.2"));
        assert!(!valid_repo(""));
        assert!(!valid_repo("onlyowner"));
        assert!(!valid_repo("a/b/c"));
        assert!(!valid_repo("a/b?x=1"));
    }

    #[test]
    fn parses_stargazers_count() {
        assert_eq!(parse_stars(r#"{"stargazers_count": 42}"#), Some(42));
        assert_eq!(parse_stars(r#"{"stargazers_count": 0}"#), Some(0));
        assert_eq!(parse_stars(r#"{"name":"pled"}"#), None);
        assert_eq!(parse_stars("not json"), None);
    }

    #[test]
    fn rate_limit_backoff_honors_and_clamps_retry_after() {
        let mut h = header::HeaderMap::new();
        h.insert(header::RETRY_AFTER, "600".parse().unwrap());
        assert_eq!(
            rate_limit_backoff(StatusCode::TOO_MANY_REQUESTS, &h),
            Duration::from_secs(600)
        );
        h.insert(header::RETRY_AFTER, "99999".parse().unwrap());
        assert_eq!(
            rate_limit_backoff(StatusCode::FORBIDDEN, &h),
            MAX_RATE_LIMIT_BACKOFF
        );
        assert_eq!(
            rate_limit_backoff(StatusCode::INTERNAL_SERVER_ERROR, &h),
            ERROR_BACKOFF
        );
    }

    #[tokio::test]
    async fn cold_cache_client_cancel_does_not_wedge_in_flight() {
        let app = Router::new().route(
            "/repos/tridtsatx/pled",
            get(|| async {
                tokio::time::sleep(Duration::from_millis(80)).await;
                r#"{"stargazers_count": 77}"#
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let stats = Arc::new(
            GitHubStats::with_api_base("tridtsatx/pled".into(), None, format!("http://{addr}"))
                .unwrap(),
        );
        // Simulate first client disconnecting before upstream replies.
        let cancel = tokio::time::timeout(Duration::from_millis(15), stats.stars()).await;
        assert!(cancel.is_err());
        // Subsequent caller still receives the completed spawned fetch.
        assert_eq!(stats.stars().await, Some(77));
    }
}
