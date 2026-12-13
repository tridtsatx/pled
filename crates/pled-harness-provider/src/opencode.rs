//! OpenCode Zen free-tier integration.
//!
//! Fetches the model catalog from `https://models.opencode.ai/api.json`,
//! filters only free models (both input and output cost zero), and provides the headers
//! required by the Zen API (`x-opencode-*`, `User-Agent`).

use std::collections::BTreeMap;
use std::io::{BufReader, Read};
use std::sync::Mutex;

use bytes::{Buf, Bytes};
use futures::{Stream, StreamExt};
use pled_harness_types::{ModelInfo, ModelRoute, Pricing};
use rand::Rng;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::openai_compat::OpenAiCompat;
use crate::{CompletionRequest, EventStream, Provider, ProviderError};

#[cfg(test)]
#[path = "opencode_tests.rs"]
mod opencode_tests;

pub const OPENCODE_ZEN_BASE_URL: &str = "https://opencode.ai/zen/v1";
pub const OPENCODE_CATALOG_URL: &str = "https://models.opencode.ai/api.json";
/// Mimic the opencode CLI version for Zen API compatibility.
pub const OPENCODE_VERSION: &str = "1.18.29";

/// Fetch the OpenCode model catalog and return only free models.
pub async fn fetch_free_models(client: &reqwest::Client) -> Result<Vec<ModelInfo>, ProviderError> {
    let mut response = client
        .get(OPENCODE_CATALOG_URL)
        .header("User-Agent", format!("opencode/{OPENCODE_VERSION}"))
        .send()
        .await
        .map_err(|e| ProviderError::Transport(format!("catalog fetch failed: {e}")))?;

    let status = response.status().as_u16();
    if status != 200 {
        let text = crate::error_body::read_error_body(&mut response).await;
        let redacted = crate::redact(&text);
        log::warn!("opencode catalog returned {status}: {redacted}");
        return Err(ProviderError::Http {
            status,
            message: crate::error_body_message(&text),
        });
    }

    read_catalog(response.bytes_stream()).await
}

/// Keep the network deadline and cancellation on the async side. Dropping the
/// sender unblocks the parser even when the HTTP body never finishes.
async fn read_catalog<E: std::fmt::Display>(
    mut chunks: impl Stream<Item = Result<Bytes, E>> + Unpin,
) -> Result<Vec<ModelInfo>, ProviderError> {
    let (tx, rx) = mpsc::channel(1);
    let parser = tokio::task::spawn_blocking(move || {
        parse_free_models(CatalogBody {
            rx,
            chunk: Bytes::new(),
        })
    });
    let mut remaining = crate::reference::MAX_JSON_BYTES;
    while let Some(chunk) = chunks.next().await {
        let chunk =
            chunk.map_err(|e| ProviderError::Transport(format!("reading catalog body: {e}")))?;
        remaining = remaining.checked_sub(chunk.len()).ok_or_else(|| {
            ProviderError::Malformed("OpenCode catalog exceeds size limit".into())
        })?;
        if tx.send(chunk).await.is_err() {
            break;
        }
    }
    drop(tx);
    parser
        .await
        .map_err(|e| ProviderError::Transport(e.to_string()))?
}

struct CatalogBody {
    rx: mpsc::Receiver<Bytes>,
    chunk: Bytes,
}

impl Read for CatalogBody {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.chunk.is_empty() {
            let Some(chunk) = self.rx.blocking_recv() else {
                return Ok(0);
            };
            self.chunk = chunk;
        }
        let n = buf.len().min(self.chunk.len());
        self.chunk.copy_to_slice(&mut buf[..n]);
        Ok(n)
    }
}

/// Serde skips every other provider while reading. Only one Zen row at a time
/// needs the dynamic metadata format shared with the other model catalogs.
#[derive(Deserialize)]
struct Catalog {
    opencode: Zen,
}

#[derive(Deserialize)]
struct Zen {
    #[serde(deserialize_with = "free_rows")]
    models: Vec<ModelInfo>,
}

fn free_rows<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<ModelInfo>, D::Error> {
    struct Rows;

    impl<'de> Visitor<'de> for Rows {
        type Value = Vec<ModelInfo>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object of OpenCode models")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            // Keep the original key order for display-name ties and last duplicate wins.
            let mut free = BTreeMap::new();
            while let Some((key, row)) = map.next_entry::<String, Value>()? {
                if let Some(model) = map_model(&row) {
                    free.insert(key, model);
                } else {
                    free.remove(&key);
                }
            }
            Ok(free.into_values().collect())
        }
    }

    deserializer.deserialize_map(Rows)
}

/// Read the multi-provider catalog, retaining only free OpenCode models.
pub fn parse_free_models(reader: impl Read) -> Result<Vec<ModelInfo>, ProviderError> {
    let catalog: Catalog = serde_json::from_reader(BufReader::new(reader))
        .map_err(|e| ProviderError::Malformed(format!("catalog JSON parse: {e}")))?;
    let mut models = catalog.opencode.models;
    models.sort_by(|a, b| a.display_name.cmp(&b.display_name));
    Ok(models)
}

fn map_model(model: &Value) -> Option<ModelInfo> {
    let cost = model.get("cost")?;
    if cost.get("input")?.as_f64()? != 0.0 || cost.get("output")?.as_f64()? != 0.0 {
        return None;
    }
    let id = model.get("id")?.as_str()?;
    let name = model.get("name").and_then(|v| v.as_str()).unwrap_or(id);

    let limit = model.get("limit");
    let context_window = limit
        .and_then(|l| l.get("context"))
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);

    let supports_reasoning = model
        .get("reasoning")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let supports_vision = model
        .get("attachment")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || model
            .get("modalities")
            .and_then(|m| m.get("input"))
            .and_then(|v| v.as_array())
            .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("image")));

    let supported_efforts = crate::catalog_efforts::efforts(model);

    let cache_read = cost.get("cache_read").and_then(Value::as_f64);

    let mut info = ModelInfo {
        route: ModelRoute::new("opencode", id),
        display_name: name.to_string(),
        context_window,
        supports_reasoning,
        supports_vision,
        supported_efforts,
        pricing: Some(Pricing {
            input_per_m: 0.0,
            output_per_m: 0.0,
            cache_read_per_m: cache_read,
            cache_write_per_m: None,
            ..Pricing::default()
        }),
        kind: crate::model_meta::kind_from_id(id),
        ..ModelInfo::default()
    };
    crate::model_meta::apply_go(&mut info, model);
    crate::model_meta::finish(&mut info);
    Some(info)
}

/// Per-process fallback `x-opencode-session` id used when a request carries no
/// `cache_key` (one-off calls, `/models` catalog fetches, etc.).
pub fn fallback_session_id() -> &'static str {
    static FALLBACK_SESSION_ID: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(random_hex_id);
    &FALLBACK_SESSION_ID
}

/// Build opencode-specific HTTP headers for Zen API requests.
///
/// These headers identify the client to the OpenCode Zen server,
/// mimicking the opencode CLI to access the free tier.
pub fn opencode_headers(session_id: &str) -> Vec<(String, String)> {
    let request_id = random_hex_id();
    vec![
        (
            "User-Agent".to_string(),
            format!("opencode/{OPENCODE_VERSION}"),
        ),
        ("x-opencode-client".to_string(), "cli".to_string()),
        ("x-opencode-session".to_string(), session_id.to_string()),
        ("x-opencode-request".to_string(), request_id),
    ]
}

/// Generate a random 32-char hex string (128 bits) for request IDs.
pub fn random_hex_id() -> String {
    let mut rng = rand::rng();
    let bytes: [u8; 16] = rng.random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// OpenCodeProvider: wraps OpenAiCompat, overrides catalog with api.json
// ---------------------------------------------------------------------------

use async_trait::async_trait;
use pled_harness_types::{ProviderConfig, ProviderDefaults};

pub struct OpenCodeProvider {
    inner: OpenAiCompat,
    catalog_cache: Mutex<Option<Vec<ModelInfo>>>,
    client: reqwest::Client,
}

impl OpenCodeProvider {
    pub fn new(
        id: String,
        cfg: ProviderConfig,
        defaults: ProviderDefaults,
        api_key: Option<String>,
        pricing: BTreeMap<String, Pricing>,
    ) -> Result<Self, ProviderError> {
        // The free-model list goes through the provider's proxy and Pled Harness's resolver too.
        let proxy_setting = pled_harness_net::ProxySetting::resolve(
            cfg.proxy.as_deref(),
            defaults.proxy.as_deref(),
        )
        .map_err(|e| ProviderError::Config(format!("provider '{id}' has invalid proxy: {e}")))?;
        let client = pled_harness_net::client_builder(&proxy_setting)
            .map_err(|e| ProviderError::Config(format!("provider '{id}' proxy error: {e}")))?
            .build()
            .map_err(|e| ProviderError::Config(format!("failed to build HTTP client: {e}")))?;
        let inner = OpenAiCompat::new(id, cfg, defaults, api_key, pricing)?.with_opencode_headers();
        Ok(Self {
            inner,
            catalog_cache: Mutex::new(None),
            client,
        })
    }
}

#[async_trait]
impl Provider for OpenCodeProvider {
    async fn prewarm(&self) {
        self.inner.prewarm().await;
    }

    fn id(&self) -> &str {
        self.inner.id()
    }

    fn cache_profile_hint(&self, model: &str) -> Option<pled_harness_types::CacheProfile> {
        self.inner.cache_profile_hint(model)
    }

    fn resends_reasoning(&self, model: &str) -> bool {
        self.inner.resends_reasoning(model)
    }

    async fn complete(&self, req: CompletionRequest) -> Result<EventStream, ProviderError> {
        self.inner.complete(req).await
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        if let Ok(guard) = self.catalog_cache.lock()
            && let Some(cached) = guard.as_ref()
        {
            return Ok(cached.clone());
        }
        self.refresh_models().await
    }

    async fn refresh_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let models = fetch_free_models(&self.client).await?;
        if let Ok(mut guard) = self.catalog_cache.lock() {
            *guard = Some(models.clone());
        }
        Ok(models)
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        // Check cached catalog first
        if let Ok(guard) = self.catalog_cache.lock()
            && let Some(cached) = guard.as_ref()
            && let Some(info) = cached.iter().find(|m| m.route.model == model)
        {
            return info.clone();
        }
        // Fallback: synthesize minimal info
        let mut info = ModelInfo {
            route: ModelRoute::new("opencode", model),
            display_name: pled_harness_types::prettify_model_name(model),
            context_window: None,
            supports_reasoning: false,
            supports_vision: false,
            supported_efforts: None,
            pricing: Some(Pricing {
                input_per_m: 0.0,
                output_per_m: 0.0,
                cache_read_per_m: Some(0.0),
                cache_write_per_m: None,
                ..Pricing::default()
            }),
            kind: crate::model_meta::kind_from_id(model),
            ..ModelInfo::default()
        };
        crate::model_meta::finish(&mut info);
        info
    }
}
