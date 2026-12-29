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
    let lower_model = req.model.to_ascii_lowercase();
    let is_dashscope_asr = lower_model.starts_with("qwen") && lower_model.contains("asr");
    let payload = build_chat_audio_payload(req, &b64, is_dashscope_asr);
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
        if is_dashscope_asr {
            return handle_dashscope_asr_http_error(status, &text, &req.pcm16, provider_label);
        }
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

fn build_chat_audio_payload(req: &SttRequest, b64: &str, is_dashscope_asr: bool) -> Value {
    let lang = req
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let prompt = req
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if is_dashscope_asr {
        // DashScope / Qwen Token Plan compatible-mode ASR expects a `data:` URI inside a
        // standalone `input_audio` user part, optional context in `system`, and `asr_options`.
        let mut messages = Vec::with_capacity(2);
        if let Some(prompt) = prompt {
            messages.push(json!({
                "role": "system",
                "content": [{ "type": "text", "text": prompt }]
            }));
        }
        messages.push(json!({
            "role": "user",
            "content": [{
                "type": "input_audio",
                "input_audio": {
                    "data": format!("data:audio/wav;base64,{b64}")
                }
            }]
        }));
        let mut asr_options = serde_json::Map::new();
        asr_options.insert("enable_itn".to_string(), Value::Bool(false));
        if let Some(lang) = lang {
            asr_options.insert("language".to_string(), Value::String(lang.to_string()));
        }
        return json!({
            "model": req.model,
            "stream": false,
            "messages": messages,
            "asr_options": Value::Object(asr_options),
        });
    }

    let mut instruction = String::from(
        "Transcribe the spoken audio verbatim. Return only the transcription text with no commentary or quotes.",
    );
    if let Some(lang) = lang {
        instruction.push_str(&format!(" Language hint: {lang}."));
    }
    if let Some(prompt) = prompt {
        instruction.push_str(&format!(" Context/vocabulary: {prompt}."));
    }
    json!({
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
    })
}

fn is_silent_pcm16(pcm16: &[u8]) -> bool {
    pcm16
        .as_chunks::<2>()
        .0
        .iter()
        .all(|pair| i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs() <= 1)
}

fn is_empty_or_empty_json_error(body: &str) -> bool {
    let trimmed = body.trim();
    trimmed.is_empty()
        || trimmed == "(empty response body)"
        || trimmed == "(empty JSON error body)"
        || matches!(
            serde_json::from_str::<Value>(trimmed),
            Ok(Value::Object(m)) if m.is_empty()
        )
}

fn handle_dashscope_asr_http_error(
    status: u16,
    text: &str,
    pcm16: &[u8],
    provider_label: &str,
) -> Result<String, ProviderError> {
    if status == 400 && is_empty_or_empty_json_error(text) {
        if is_silent_pcm16(pcm16) {
            return Ok(String::new());
        }
        return Err(ProviderError::Http {
            status,
            message:
                "DashScope ASR rejected the audio (audio may be too short or contain no speech)"
                    .to_string(),
        }
        .named(provider_label));
    }
    Err(classify_http_error(status, text).named(provider_label))
}

fn extract_content_text(content: &Value) -> Option<String> {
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

fn extract_chat_text(json: &Value) -> Option<String> {
    extract_content_text(json.pointer("/choices/0/message/content")?)
}

/// Transcribe audio via DashScope's native multimodal-generation ASR endpoint
/// (`POST /api/v1/services/aigc/multimodal-generation/generation`), used by
/// `qwen-audio-3.0-asr-flash` / `3.1` on Qwen Token Plan and QwenCloud MaaS.
pub(crate) async fn transcribe_dashscope_asr(
    client: &pled_harness_net::HttpClient,
    url: &str,
    api_key: Option<&str>,
    extra_headers: &[(String, String)],
    req: &SttRequest,
    provider_label: &str,
) -> Result<String, ProviderError> {
    let wav = encode_wav_pcm16(&req.pcm16, req.sample_rate);
    let b64 = base64::engine::general_purpose::STANDARD.encode(wav);
    let payload = build_dashscope_asr_payload(req, &b64);
    let body = serde_json::to_vec(&payload)
        .map_err(|err| ProviderError::Config(format!("failed to encode ASR payload: {err}")))?;

    let mut builder = client
        .post(url)
        .timeout(BATCH_TIMEOUT)
        .header("Content-Type", "application/json")
        .header("X-DashScope-SSE", "disable")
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
        return handle_dashscope_asr_http_error(status, &text, &req.pcm16, provider_label);
    }

    let raw = read_json_body(&mut resp).await?;
    let json: Value = serde_json::from_str(&raw).map_err(|err| {
        ProviderError::Malformed(format!("invalid DashScope ASR response: {err}"))
    })?;
    extract_dashscope_asr_text(&json).ok_or_else(|| {
        ProviderError::Malformed("DashScope ASR response missing output text".into())
    })
}

fn build_dashscope_asr_payload(req: &SttRequest, b64: &str) -> Value {
    let mut messages = Vec::with_capacity(2);
    if let Some(prompt) = req
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let clipped: String = prompt.chars().take(400).collect();
        messages.push(json!({
            "role": "user",
            "content": [{ "type": "input_text", "text": clipped }]
        }));
    }
    messages.push(json!({
        "role": "user",
        "content": [{
            "type": "input_audio",
            "input_audio": {
                "data": format!("data:audio/wav;base64,{b64}")
            }
        }]
    }));

    let mut params = serde_json::Map::new();
    params.insert("format".to_string(), Value::String("wav".to_string()));
    params.insert(
        "sample_rate".to_string(),
        Value::String(req.sample_rate.to_string()),
    );
    if let Some(lang) = req
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        params.insert("language_hints".to_string(), json!([lang]));
    }

    json!({
        "model": req.model,
        "input": { "messages": messages },
        "parameters": Value::Object(params),
    })
}

fn extract_dashscope_asr_text(json: &Value) -> Option<String> {
    if let Some(text) = json.pointer("/output/text").and_then(Value::as_str) {
        return Some(text.trim().to_string());
    }
    if let Some(text) = json
        .pointer("/output/sentence/text")
        .and_then(Value::as_str)
    {
        return Some(text.trim().to_string());
    }
    if let Some(sentences) = json.pointer("/output/sentences").and_then(Value::as_array) {
        let mut saw_text = false;
        let parts: Vec<&str> = sentences
            .iter()
            .filter_map(|s| {
                let t = s.get("text").and_then(Value::as_str)?;
                saw_text = true;
                let trimmed = t.trim();
                (!trimmed.is_empty()).then_some(trimmed)
            })
            .collect();
        if saw_text || sentences.is_empty() {
            return Some(parts.join(" "));
        }
    }
    if let Some(content) = json.pointer("/output/choices/0/message/content")
        && let Some(text) = extract_content_text(content)
    {
        return Some(text);
    }
    extract_chat_text(json)
}

#[cfg(test)]
#[path = "openai_tests.rs"]
mod openai_tests;
