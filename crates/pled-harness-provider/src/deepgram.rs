//! Deepgram speech-to-text provider (REST `/v1/listen` + real-time WebSocket).

use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::{
    ModelInfo, ModelKind, ModelRoute, ProviderConfig, ProviderDefaults, ProviderDialect,
};
use serde_json::Value;

use crate::error_body::{read_error_body, read_json_body};
use crate::post::classify_http_error;
use crate::stt::audio::encode_wav_pcm16;
use crate::stt::{SttRequest, SttSession};
use crate::{CompletionRequest, EventStream, Provider, ProviderError};

const DEFAULT_CONNECT_SECS: u64 = 30;
const BATCH_TIMEOUT: Duration = Duration::from_secs(45);

const MODELS: &[(&str, &str)] = &[
    ("nova-3", "Nova 3"),
    ("nova-2", "Nova 2"),
    ("flux-general-en", "Flux General EN"),
];

pub struct DeepgramProvider {
    id: String,
    cfg: ProviderConfig,
    api_key: Option<String>,
    client: pled_harness_net::HttpClient,
}

impl DeepgramProvider {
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
            .map(|(id, name)| ModelInfo {
                route: ModelRoute::new(self.id.clone(), *id),
                display_name: (*name).to_string(),
                kind: ModelKind::Stt,
                supports_audio: true,
                supports_realtime_stt: true,
                ..ModelInfo::default()
            })
            .collect()
    }
}

#[async_trait]
impl Provider for DeepgramProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn telemetry_provider(&self) -> Option<&'static str> {
        crate::builtin::telemetry_provider(&self.id, &self.cfg)
    }

    async fn complete(&self, _req: CompletionRequest) -> Result<EventStream, ProviderError> {
        Err(ProviderError::Rejected(
            "deepgram is a speech-to-text provider and does not support chat completions"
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
        let name = MODELS
            .iter()
            .find(|(id, _)| *id == model)
            .map(|(_, name)| (*name).to_string())
            .unwrap_or_else(|| pled_harness_types::prettify_model_name(model));
        ModelInfo {
            route: ModelRoute::new(self.id.clone(), model),
            display_name: name,
            kind: ModelKind::Stt,
            supports_audio: true,
            supports_realtime_stt: true,
            ..ModelInfo::default()
        }
    }

    fn supports_stt(&self) -> bool {
        true
    }

    fn supports_stt_stream(&self, _model: &str) -> bool {
        true
    }

    async fn transcribe(&self, req: SttRequest) -> Result<String, ProviderError> {
        let raw_url = self.cfg.stt_url_for(ProviderDialect::Deepgram);
        let mut url = url::Url::parse(&raw_url).map_err(|err| {
            ProviderError::Config(format!("invalid Deepgram URL '{raw_url}': {err}"))
        })?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("model", &req.model)
                .append_pair("smart_format", "true")
                .append_pair("punctuate", "true");
            if let Some(lang) = req
                .language
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                q.append_pair("language", lang);
            }
        }
        let wav = encode_wav_pcm16(&req.pcm16, req.sample_rate);
        let mut builder = self
            .client
            .post(url.as_str())
            .timeout(BATCH_TIMEOUT)
            .header("Content-Type", "audio/wav")
            .body(wav);
        if let Some(key) = self.api_key.as_deref().filter(|k| !k.is_empty()) {
            builder = builder.header("Authorization", format!("Token {key}"));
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
        let body = read_json_body(&mut resp).await?;
        let json: Value = serde_json::from_str(&body)
            .map_err(|err| ProviderError::Malformed(format!("invalid Deepgram JSON: {err}")))?;
        json.pointer("/results/channels/0/alternatives/0/transcript")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .ok_or_else(|| {
                ProviderError::Malformed("Deepgram response missing transcript".to_string())
            })
    }

    async fn start_stt_stream(&self, req: SttRequest) -> Result<SttSession, ProviderError> {
        crate::stt::deepgram_realtime::start_stream(
            &self.cfg.base_url,
            self.api_key.as_deref(),
            &req,
        )
        .await
    }
}
