//! Merge configured and remote models and resolve image input support.

use std::collections::HashSet;

use pled_harness_types::ModelInfo;
use serde_json::Value;

use super::{OpenAiCompat, redact};
use crate::{Provider, ProviderError, vision};

/// Model ids suggesting image input: OpenAI vision families, the VLM naming
/// conventions (`*-vl`, `*4v`, llava/pixtral/…), and the multimodal frontier
/// models gateways like OpenRouter relay verbatim.
const VISION_KEYWORDS: &[&str] = &[
    "vision",
    "-vl",
    "4v",
    "llava",
    "pixtral",
    "moondream",
    "internvl",
    "minicpm-v",
    "gpt-4o",
    "gpt-4.1",
    "gpt-5",
    "o1",
    "o3",
    "o4",
    "chatgpt",
    "claude",
    "gemini",
    "llama-4",
    "mistral-small-3",
    "mistral-medium",
    "grok-4",
    "grok-2-vision",
];

/// Keyword hits that are known to lack image input; checked first so a false
/// positive degrades to text instead of failing the request.
const VISION_EXCLUDE: &[&str] = &["o1-mini", "o1-preview", "o3-mini", "claude-2", "instant"];

/// Whether the model accepts `image_url` parts. Substring heuristic — a miss
/// degrades images to text, so the list errs toward the well-known families.
pub fn model_supports_vision(model: &str) -> bool {
    let lower = model.to_ascii_lowercase();
    if VISION_EXCLUDE.iter().any(|&k| lower.contains(k)) {
        return false;
    }
    VISION_KEYWORDS.iter().any(|&k| lower.contains(k))
}

impl OpenAiCompat {
    /// Whether images go out as inline base64 parts or degrade to text
    /// placeholders. A model entry that names `vision` wins; otherwise the live
    /// catalogue when it declared input modalities, else the id heuristic, so a
    /// multimodal model on an unusual id still gets images.
    pub(super) fn vision_for(&self, model: &str) -> bool {
        if let Some(pinned) = self
            .cfg
            .models
            .iter()
            .find(|m| m.id == model)
            .and_then(|m| m.vision)
        {
            return pinned;
        }
        let listed = self
            .catalog_cache
            .lock()
            .ok()
            .and_then(|guard| {
                guard
                    .as_ref()?
                    .iter()
                    .find(|m| m.route.model == model)
                    .map(|m| m.supports_vision)
            })
            .unwrap_or_else(|| model_supports_vision(model));
        listed || self.reference_vision(model)
    }

    /// Whether the models.dev reference lists image input for `model`.
    fn reference_vision(&self, model: &str) -> bool {
        self.reference
            .as_ref()
            .and_then(|reference| reference.snapshot())
            .is_some_and(|index| index.resolve(model).is_some_and(|found| found.entry.vision))
    }

    /// A model entry that names `vision` explicitly; the catalogue must not override it.
    fn vision_pinned(&self, model: &str) -> bool {
        self.cfg
            .models
            .iter()
            .any(|m| m.id == model && m.vision.is_some())
    }

    pub fn clear_catalog_cache(&self) {
        if let Ok(mut guard) = self.catalog_cache.lock() {
            *guard = None;
        }
    }

    pub(super) fn configured_models(&self) -> Vec<ModelInfo> {
        let mut configured = Vec::new();
        let mut seen = HashSet::new();
        for m in &self.cfg.models {
            if seen.insert(m.id.clone()) {
                configured.push(self.model_info(&m.id));
            }
        }
        configured
    }

    pub(super) async fn fetch_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        if !self.cfg.catalog {
            let configured_models = self.configured_models();
            if let Ok(mut guard) = self.catalog_cache.lock() {
                *guard = Some(configured_models.clone());
            }
            return Ok(configured_models);
        }

        let url = self.cfg.models_url();
        let mut req_builder = self.client.get(&url);
        if let Some(key) = &self.api_key
            && !key.is_empty()
        {
            req_builder = req_builder.header("Authorization", format!("Bearer {key}"));
        }
        for (k, v) in self.request_headers(None) {
            req_builder = req_builder.header(k, v);
        }

        let mut response = match req_builder.send().await {
            Ok(resp) => resp,
            Err(err) => {
                let url_redacted = redact(&url);
                log::warn!("failed to fetch models from {url_redacted}: {err}");
                return Err(ProviderError::Transport(err.to_string()));
            }
        };

        if !response.status().is_success() {
            let status = response.status().as_u16();
            let text = crate::error_body::read_error_body(&mut response).await;
            let redacted_text = redact(&text);
            log::trace!("models response body: {redacted_text}");
            let url_redacted = redact(&url);
            log::warn!("models endpoint {url_redacted} returned status {status}: {redacted_text}");
            return Err(ProviderError::Http {
                status,
                message: crate::error_body_message(&text),
            });
        }

        let json_text = crate::error_body::read_catalog_body(&mut response).await?;
        if log::log_enabled!(log::Level::Trace) {
            let redacted_json = redact(&json_text);
            log::trace!("models response body: {redacted_json}");
        }
        let json_val = match serde_json::from_str::<Value>(&json_text) {
            Ok(j) => j,
            Err(err) => {
                let url_redacted = redact(&url);
                log::warn!("failed to parse JSON from {url_redacted}: {err}");
                return Err(ProviderError::Malformed(format!(
                    "{err}: {}",
                    crate::error_body_message(&json_text)
                )));
            }
        };

        let is_builtin_fallback =
            crate::builtin::is_builtin_static_models(&self.id, &self.cfg.models);
        let mut all_models = if is_builtin_fallback {
            Vec::new()
        } else {
            self.configured_models()
        };
        let mut seen = HashSet::new();
        // Configured rows keep their position and pins, not a blank privacy
        // record in place of the provider's go.zdr (e.g. after a tier edit).
        let configured = all_models.len();
        if let Some(data) = json_val.get("data").and_then(|v| v.as_array()) {
            for item in data {
                if let Some(id) = item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(|id| self.compat.model_id(id))
                    && seen.insert(id)
                {
                    if let Some(row) = all_models[..configured]
                        .iter_mut()
                        .find(|m| m.route.model == id)
                    {
                        crate::model_meta::apply_pricing(row, item);
                        crate::model_meta::apply_go(row, item);
                        continue;
                    }
                    let mut info = self.model_info(id);
                    if let Some(declared) = vision::catalog_vision(item)
                        && !self.vision_pinned(id)
                    {
                        info.supports_vision = declared;
                    }
                    if info.supported_efforts.is_none() {
                        // Most OpenAI-compatible `/models` payloads name no
                        // levels at all — not even OpenRouter's
                        // `supported_parameters`, which names the parameter and
                        // not its values. The few that do enumerate them
                        // (GitHub Copilot, gateways fronting the ChatGPT
                        // catalog) are the only honest source of an
                        // unsupported list; everything else stays `None`.
                        info.supported_efforts = crate::catalog_efforts::efforts(item);
                    }
                    let pinned = self.cfg.reasoning.is_some();
                    crate::model_meta::apply_catalog_item(
                        &mut info,
                        item,
                        self.compat.reasoning_wire(id),
                        !pinned,
                    );
                    all_models.push(info);
                }
            }
        }

        if let Ok(mut guard) = self.catalog_cache.lock() {
            *guard = Some(all_models.clone());
        }
        Ok(all_models)
    }
}
