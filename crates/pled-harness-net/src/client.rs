//! [`HttpClient`]: a reqwest client that sends requests to a host remembered as
//! HTTP/1.1-only (after an HTTP/2 stall, see [`crate::http1_hosts`]) through an
//! HTTP/1.1 twin built on first need, and can pre-warm a connection.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::{ProxyError, ProxySetting, client_builder, client_builder_http1};

/// A pre-warm gives up after this long; it is only an optimisation.
const PREWARM_TIMEOUT: Duration = Duration::from_secs(10);

/// `[network.autotune] prewarm`; off until the daemon installs the policy.
static PREWARM: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_prewarm_enabled(enabled: bool) {
    PREWARM.store(enabled, Ordering::Relaxed);
}

type Configure = Arc<dyn Fn(reqwest::ClientBuilder) -> reqwest::ClientBuilder + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error(transparent)]
    Proxy(#[from] ProxyError),
    #[error("failed to build HTTP client: {0}")]
    Build(#[source] reqwest::Error),
    /// A response body went over the cap given to [`crate::read_body_capped`].
    #[error("response body exceeds the {limit}-byte limit")]
    BodyTooLarge { limit: usize },
    #[error("failed to read the response body: {0}")]
    BodyRead(#[source] reqwest::Error),
}

/// Cheap to clone (shares the pools).
#[derive(Clone)]
pub struct HttpClient {
    inner: Arc<Inner>,
}

struct Inner {
    primary: reqwest::Client,
    /// How to build the HTTP/1.1 twin; `None` for a wrapped foreign client.
    recipe: Option<(ProxySetting, Configure)>,
    /// Built on the first request to an HTTP/1.1-only host; `None` inside when
    /// building failed (the primary client is used then).
    http1: OnceLock<Option<reqwest::Client>>,
    /// Origin and time of the last pre-warm, so a burst of sessions opens one connection.
    last_prewarm: Mutex<Option<(String, Instant)>>,
}

impl HttpClient {
    /// Build with `setting` (see [`client_builder`]); `configure` adds the
    /// caller's timeouts and headers and is kept to build the HTTP/1.1 twin.
    pub fn build(
        setting: &ProxySetting,
        configure: impl Fn(reqwest::ClientBuilder) -> reqwest::ClientBuilder + Send + Sync + 'static,
    ) -> Result<Self, ClientError> {
        let configure: Configure = Arc::new(configure);
        let primary = configure(client_builder(setting)?)
            .build()
            .map_err(ClientError::Build)?;
        Ok(Self::with(primary, Some((setting.clone(), configure))))
    }

    /// Wrap an existing client: no HTTP/1.1 switching (tests, foreign clients).
    pub fn from_client(client: reqwest::Client) -> Self {
        Self::with(client, None)
    }

    fn with(primary: reqwest::Client, recipe: Option<(ProxySetting, Configure)>) -> Self {
        Self {
            inner: Arc::new(Inner {
                primary,
                recipe,
                http1: OnceLock::new(),
                last_prewarm: Mutex::new(None),
            }),
        }
    }

    /// The client for `url`: the HTTP/1.1 twin when its host stalled on HTTP/2.
    pub fn for_url(&self, url: &str) -> &reqwest::Client {
        let http1 = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(crate::http1_hosts::prefers_http1))
            .unwrap_or(false);
        if http1 && let Some(client) = self.http1() {
            return client;
        }
        &self.inner.primary
    }

    fn http1(&self) -> Option<&reqwest::Client> {
        self.inner
            .http1
            .get_or_init(|| {
                let (setting, configure) = self.inner.recipe.as_ref()?;
                let built = client_builder_http1(setting)
                    .map_err(|err| err.to_string())
                    .and_then(|b| {
                        configure(b)
                            .http1_only()
                            .build()
                            .map_err(|err| err.to_string())
                    });
                built
                    .inspect_err(|err| log::warn!("cannot build the HTTP/1.1 client: {err}"))
                    .ok()
            })
            .as_ref()
    }

    pub fn get(&self, url: &str) -> reqwest::RequestBuilder {
        self.for_url(url).get(url)
    }

    pub fn post(&self, url: &str) -> reqwest::RequestBuilder {
        self.for_url(url).post(url)
    }

    pub fn request(&self, method: reqwest::Method, url: &str) -> reqwest::RequestBuilder {
        self.for_url(url).request(method, url)
    }

    /// Open (DNS, TCP, TLS) the connection to `base_url`'s origin so the first
    /// real request skips the handshake. One credential-free `HEAD /`; the
    /// pooled connection then lives for the pool's idle timeout, nothing keeps
    /// it alive. Skipped when `[network.autotune] prewarm` is off or the same
    /// origin was warmed within that timeout.
    pub async fn prewarm(&self, base_url: &str) {
        if !PREWARM.load(Ordering::Relaxed) {
            return;
        }
        let Some(origin) = origin_of(base_url) else {
            return;
        };
        {
            let mut last = self
                .inner
                .last_prewarm
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            if last.as_ref().is_some_and(|(warm, at)| {
                *warm == origin && at.elapsed() < crate::POOL_IDLE_TIMEOUT
            }) {
                return;
            }
            *last = Some((origin.clone(), Instant::now()));
        }
        let started = Instant::now();
        match tokio::time::timeout(PREWARM_TIMEOUT, self.for_url(&origin).head(&origin).send())
            .await
        {
            Ok(Ok(response)) => log::debug!(
                "pre-warmed {origin} ({:?}, {} ms)",
                response.version(),
                started.elapsed().as_millis()
            ),
            Ok(Err(err)) => log::debug!("pre-warm of {origin} failed: {err}"),
            Err(_) => log::debug!("pre-warm of {origin} timed out"),
        }
    }
}

/// Methods not wrapped above (`execute`, `head`, …) use the primary client.
impl std::ops::Deref for HttpClient {
    type Target = reqwest::Client;

    fn deref(&self) -> &reqwest::Client {
        &self.inner.primary
    }
}

impl From<reqwest::Client> for HttpClient {
    fn from(client: reqwest::Client) -> Self {
        Self::from_client(client)
    }
}

impl std::fmt::Debug for HttpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpClient")
            .field(
                "http1_twin",
                &self.inner.http1.get().is_some_and(Option::is_some),
            )
            .finish_non_exhaustive()
    }
}

/// `https://host[:port]/` of `url`.
fn origin_of(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    // IPv6 hosts come back bracketed.
    let host = parsed.host_str()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    Some(match parsed.port() {
        Some(port) => format!("{}://{host}:{port}/", parsed.scheme()),
        None => format!("{}://{host}/", parsed.scheme()),
    })
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod client_tests;
