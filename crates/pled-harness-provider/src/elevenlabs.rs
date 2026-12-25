//! ElevenLabs Scribe speech-to-text provider (multipart REST + real-time WebSocket).

use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::{
    ModelInfo, ModelKind, ModelRoute, ProviderConfig, ProviderDefaults, ProviderDialect,
};
use serde_json::Value;

use crate::error_body::{read_error_body, read_json_body};
use crate::post::classify_http_error;
use crate::stt::audio::encode_wav_pcm16;
use crate::stt::multipart::MultipartBuilder;
use crate::stt::{SttRequest, SttSession};
use crate::{CompletionRequest, EventStream, Provider, ProviderError};

const DEFAULT_CONNECT_SECS: u64 = 30;
const BATCH_TIMEOUT: Duration = Duration::from_secs(45);

const MODELS: &[(&str, &str, bool)] = &[
    ("scribe_v2", "Scribe v2", true),
    ("scribe_v2_realtime", "Scribe v2 Realtime", true),
    ("scribe_v1", "Scribe v1", false),
];

fn batch_model_id(model: &str) -> &str {
    match model {
        "scribe_v2_realtime" => "scribe_v2",
        other => other,
    }
}

pub struct ElevenLabsProvider {
    id: String,
    cfg: ProviderConfig,
    api_key: Option<String>,
    client: pled_harness_net::HttpClient,
}

impl ElevenLabsProvider {
    pub fn new(
        id: impl Into<String>,
        cfg: ProviderConfig,
        defaults: ProviderDefaults,
        api_key: Option<String>,
    ) -> Result<Self, ProviderError> {
        let id = id.into();
        if cfg.base_url.trim().is_empty() {
            return Err(ProviderError::Config(format!(
                "provider '{id}' has empty base_url"
            )));
        }
        let proxy_setting = pled_harness_net::ProxySetting::resolve(
            cfg.proxy.as_deref(),
            defaults.proxy.as_deref(),
        )
        .map_err(|e| ProviderError::Config(format!("provider '{id}' has invalid proxy: {e}")))?;
        let connect = Duration::from_secs(cfg.timeouts.connect_secs_or(DEFAULT_CONNECT_SECS));
        let client = pled_harness_net::HttpClient::build(&proxy_setting, move |b| {
            b.connect_timeout(connect)
                .user_agent(format!("pled/{}", env!("CARGO_PKG_VERSION")))
        })
        .map_err(|e| ProviderError::Config(format!("provider '{id}': {e}")))?;
        Ok(Self {
            id,
            cfg,
            api_key,
            client,
        })
    }

    fn models(&self) -> Vec<ModelInfo> {
        MODELS
            .iter()
            .map(|(id, name, realtime)| ModelInfo {
                route: ModelRoute::new(self.id.clone(), *id),
                display_name: (*name).to_string(),
                kind: ModelKind::Stt,
                supports_audio: true,
                supports_realtime_stt: *realtime,
                ..ModelInfo::default()
            })
            .collect()
    }
}

#[async_trait]
impl Provider for ElevenLabsProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn telemetry_provider(&self) -> Option<&'static str> {
        crate::builtin::telemetry_provider(&self.id, &self.cfg)
    }

    async fn complete(&self, _req: CompletionRequest) -> Result<EventStream, ProviderError> {
        Err(ProviderError::Rejected(
            "elevenlabs is a speech-to-text provider and does not support chat completions"
                .to_string(),
        ))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(self.models())
    }

    fn fallback_models(&self) -> Vec<ModelInfo> {
        self.models()
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        let (name, realtime) = MODELS
            .iter()
            .find(|(id, _, _)| *id == model)
            .map(|(_, name, rt)| ((*name).to_string(), *rt))
            .unwrap_or_else(|| {
                (
                    pled_harness_types::prettify_model_name(model),
                    model.contains("realtime"),
                )
            });
        ModelInfo {
            route: ModelRoute::new(self.id.clone(), model),
            display_name: name,
            kind: ModelKind::Stt,
            supports_audio: true,
            supports_realtime_stt: realtime,
            ..ModelInfo::default()
        }
    }

    fn supports_stt(&self) -> bool {
        true
    }

    fn supports_stt_stream(&self, model: &str) -> bool {
        model != "scribe_v1"
    }

    async fn transcribe(&self, req: SttRequest) -> Result<String, ProviderError> {
        let url = self.cfg.stt_url_for(ProviderDialect::ElevenLabs);
        let wav = encode_wav_pcm16(&req.pcm16, req.sample_rate);
        let mut form = MultipartBuilder::new().field("model_id", batch_model_id(&req.model));
        if let Some(lang) = req
            .language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            form = form.field("language_code", lang);
        }
        let (content_type, body) = form.file("file", "audio.wav", "audio/wav", &wav).finish();

        let mut builder = self
            .client
            .post(&url)
            .timeout(BATCH_TIMEOUT)
            .header("Content-Type", content_type)
            .body(body);
        if let Some(key) = self.api_key.as_deref().filter(|k| !k.is_empty()) {
            builder = builder.header("xi-api-key", key);
        }
        for (k, v) in &self.cfg.headers {
            builder = builder.header(k, v);
        }
        let mut resp = builder
            .send()
            .await
            .map_err(|err| ProviderError::Transport(err.to_string()))?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = read_error_body(&mut resp).await;
            return Err(classify_http_error(status, &text).named(&crate::provider_label(&self.id)));
        }
        let raw = read_json_body(&mut resp).await?;
        let json: Value = serde_json::from_str(&raw)
            .map_err(|err| ProviderError::Malformed(format!("invalid ElevenLabs JSON: {err}")))?;
        json.get("text")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .ok_or_else(|| {
                ProviderError::Malformed("ElevenLabs response missing text field".to_string())
            })
    }

    async fn start_stt_stream(&self, req: SttRequest) -> Result<SttSession, ProviderError> {
        crate::stt::elevenlabs_realtime::start_stream(
            &self.cfg.base_url,
            self.api_key.as_deref(),
            &req,
        )
        .await
    }
}
