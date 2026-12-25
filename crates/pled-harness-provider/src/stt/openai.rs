//! Batch STT helpers: OpenAI-compatible multipart `/audio/transcriptions` and
//! multimodal `/chat/completions` `input_audio`.

use std::time::Duration;

use base64::Engine as _;
use serde_json::{Value, json};

use super::SttRequest;
use super::audio::encode_wav_pcm16;
use super::multipart::MultipartBuilder;
use crate::ProviderError;
use crate::error_body::{read_error_body, read_json_body};
use crate::post::classify_http_error;

const BATCH_TIMEOUT: Duration = Duration::from_secs(45);

/// Send audio as multipart `POST /audio/transcriptions` (OpenAI, Groq, Mistral,
/// Together, DeepInfra, Fireworks, SiliconFlow, Z.AI/Zhipu, whisper.cpp, speaches, vLLM).
pub(crate) async fn transcribe_multipart(
    client: &pled_harness_net::HttpClient,
    url: &str,
    api_key: Option<&str>,
    extra_headers: &[(String, String)],
    req: &SttRequest,
    provider_label: &str,
) -> Result<String, ProviderError> {
    let wav = encode_wav_pcm16(&req.pcm16, req.sample_rate);
    let mut form = MultipartBuilder::new().field("model", &req.model);
    if let Some(lang) = req
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        form = form.field("language", lang);
    }
    if let Some(prompt) = req
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        form = form.field("prompt", prompt);
    }
    let (content_type, body) = form.file("file", "audio.wav", "audio/wav", &wav).finish();

    let mut builder = client
        .post(url)
        .timeout(BATCH_TIMEOUT)
        .header("Content-Type", content_type)
        .body(body);
    if let Some(key) = api_key.filter(|k| !k.is_empty()) {
        builder = builder.header("Authorization", format!("Bearer {key}"));
    }
    for (k, v) in extra_headers {
        builder = builder.header(k, v);
    }

    let mut resp = builder
        .send()
        .await
        .map_err(|err| ProviderError::Transport(err.to_string()))?;
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let text = read_error_body(&mut resp).await;
        return Err(classify_http_error(status, &text).named(provider_label));
    }

    let raw = read_json_body(&mut resp).await?;
    if let Ok(json) = serde_json::from_str::<Value>(&raw)
        && let Some(text) = json.get("text").and_then(Value::as_str)
    {
        return Ok(text.trim().to_string());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        Err(ProviderError::Malformed(
            "STT response contained no transcript text".to_string(),
        ))
    } else {
        Ok(trimmed.to_string())
    }
}

/// Transcribe audio via multimodal OpenAI-compatible `/chat/completions` (`input_audio`),
/// used by Gemini, OpenRouter audio-capable chat models, and DashScope `qwen3-asr-flash`.
pub(crate) async fn transcribe_chat_audio(
    client: &pled_harness_net::HttpClient,
    url: &str,
    api_key: Option<&str>,
    extra_headers: &[(String, String)],
    req: &SttRequest,
    provider_label: &str,
) -> Result<String, ProviderError> {
    let wav = encode_wav_pcm16(&req.pcm16, req.sample_rate);
    let b64 = base64::engine::general_purpose::STANDARD.encode(wav);
    let mut instruction = String::from(
        "Transcribe the spoken audio verbatim. Return only the transcription text with no commentary or quotes.",
    );
    if let Some(lang) = req
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        instruction.push_str(&format!(" Language hint: {lang}."));
    }
    if let Some(prompt) = req
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        instruction.push_str(&format!(" Context/vocabulary: {prompt}."));
    }

    let payload = json!({
        "model": req.model,
        "stream": false,
        "messages": [{
            "role": "user",
            "content": [
                { "type": "text", "text": instruction },
                {
                    "type": "input_audio",
                    "input_audio": {
                        "data": b64,
                        "format": "wav"
                    }
                }
            ]
        }]
    });
    let body = serde_json::to_vec(&payload)
        .map_err(|err| ProviderError::Config(format!("failed to encode STT payload: {err}")))?;

    let mut builder = client
        .post(url)
        .timeout(BATCH_TIMEOUT)
        .header("Content-Type", "application/json")
        .body(body);
    if let Some(key) = api_key.filter(|k| !k.is_empty()) {
        builder = builder.header("Authorization", format!("Bearer {key}"));
    }
    for (k, v) in extra_headers {
        builder = builder.header(k, v);
    }

    let mut resp = builder
        .send()
        .await
        .map_err(|err| ProviderError::Transport(err.to_string()))?;
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let text = read_error_body(&mut resp).await;
        return Err(classify_http_error(status, &text).named(provider_label));
    }

    let raw = read_json_body(&mut resp).await?;
    let json: Value = serde_json::from_str(&raw).map_err(|err| {
        ProviderError::Malformed(format!("invalid chat audio STT response: {err}"))
    })?;
    extract_chat_text(&json).ok_or_else(|| {
        ProviderError::Malformed(
            "chat audio STT response missing choices[0].message.content".into(),
        )
    })
}

fn extract_chat_text(json: &Value) -> Option<String> {
    let content = json.pointer("/choices/0/message/content")?;
    if let Some(s) = content.as_str() {
        return Some(s.trim().to_string());
    }
    if let Some(parts) = content.as_array() {
        let text: String = parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect();
        return Some(text.trim().to_string());
    }
    None
}
