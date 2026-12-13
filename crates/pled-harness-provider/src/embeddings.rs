//! OpenAI-compatible `POST {base_url}/embeddings`: the request side of memory's provider
//! embedder. Same plumbing as chat completions (per-account governor, retry/backoff with
//! `Retry-After`, redacted logs, configured headers and proxy), but a plain JSON reply.
//!
//! Bounds: at most [`MAX_INPUTS_PER_REQUEST`] inputs of [`MAX_INPUT_CHARS`] characters per
//! request (longer texts are cut, more texts are split into several requests), and the
//! reply is read up to [`MAX_REPLY_BYTES`] under a deadline.

use std::cell::RefCell;
use std::future::poll_fn;
use std::time::{Duration, Instant};

use pled_harness_types::{Effort, ModelRoute, Usage};
use serde_json::{Value, json};

use crate::governor::governor_for;
use crate::openai_compat::OpenAiCompat;
use crate::post::{HttpPost, post_with_retries};
use crate::{ProviderError, RetryBudget};

/// Inputs per request; also the cap providers commonly document (OpenAI: 2048, but
/// per-request token limits bite far earlier with long texts).
pub const MAX_INPUTS_PER_REQUEST: usize = 64;
/// Characters of one input actually sent (~2k tokens); memory entries are far shorter.
pub const MAX_INPUT_CHARS: usize = 8000;
/// 64 inputs x 3072 dimensions as JSON is ~2.5 MB; this is the hard stop.
pub const MAX_REPLY_BYTES: usize = 16 * 1024 * 1024;
/// Whole-reply read deadline (the headers wait is bounded separately).
const REPLY_READ_TIMEOUT: Duration = Duration::from_secs(60);

fn clip(input: &str) -> &str {
    match input.char_indices().nth(MAX_INPUT_CHARS) {
        Some((end, _)) => &input[..end],
        None => input,
    }
}

/// One accepted HTTP batch. A missing usage report stays unpriced.
pub struct EmbeddingCall {
    pub route: ModelRoute,
    pub usage: Usage,
    pub duration: Duration,
}

tokio::task_local! {
    // A provider is shared by sessions. Never publish a session toggle process-wide.
    static EMBEDDING_ZDR: bool;
    static EMBEDDING_CALLS: RefCell<Vec<EmbeddingCall>>;
}

impl dyn crate::Provider {
    /// Retain at most one observation per input chunk, including earlier
    /// successes if a later batch fails or a policy recheck cancels it.
    pub async fn embed_measured(
        &self,
        model: &str,
        inputs: &[String],
        check: impl Fn() -> Result<bool, ProviderError>,
        cancelled: impl Future<Output = ()>,
    ) -> (Result<Vec<Vec<f32>>, ProviderError>, Vec<EmbeddingCall>) {
        EMBEDDING_CALLS
            .scope(RefCell::default(), async {
                // Cancel only the network work, never discard earlier accepted batches.
                let result = tokio::select! {
                    biased;
                    _ = cancelled => Err(ProviderError::Cancelled),
                    result = self.embed_checked(model, inputs, check) => result,
                };
                (result, EMBEDDING_CALLS.with(RefCell::take))
            })
            .await
    }

    /// Check the live route before dispatch and on resumption (including after a
    /// governor wait or retry backoff). A body encoded without ZDR cannot be reused
    /// if the policy tightened while it was queued.
    pub async fn embed_checked(
        &self,
        model: &str,
        inputs: &[String],
        check: impl Fn() -> Result<bool, ProviderError>,
    ) -> Result<Vec<Vec<f32>>, ProviderError> {
        let zdr = check()?;
        let mut request = std::pin::pin!(EMBEDDING_ZDR.scope(zdr, self.embed(model, inputs)));
        poll_fn(|cx| {
            if check()? && !zdr {
                return std::task::Poll::Ready(Err(ProviderError::Config(
                    "zdr_blocked: embedding policy changed while waiting".into(),
                )));
            }
            request.as_mut().poll(cx)
        })
        .await
    }
}

/// The request body for one chunk of inputs.
pub(crate) fn request_body(model: &str, inputs: &[String], base_url: &str, zdr: bool) -> Value {
    let mut body = serde_json::Map::new();
    body.insert("model".into(), json!(model));
    body.insert(
        "input".into(),
        Value::Array(inputs.iter().map(|s| Value::from(clip(s))).collect()),
    );
    body.insert("encoding_format".into(), json!("float"));
    crate::zdr::route_zdr_only(&mut body, base_url, zdr);
    Value::Object(body)
}

/// Vectors of an `/embeddings` reply, in input order. Checks the count and that every
/// vector is non-empty, finite and of one dimension.
pub(crate) fn parse_reply(reply: &Value, expected: usize) -> Result<Vec<Vec<f32>>, ProviderError> {
    let bad = |what: &str| ProviderError::Malformed(format!("embeddings reply: {what}"));
    let data = reply
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("no `data` array"))?;
    if data.len() != expected {
        return Err(bad(&format!(
            "{} vectors for {expected} inputs",
            data.len()
        )));
    }
    let mut slots: Vec<Option<Vec<f32>>> = vec![None; expected];
    for (position, item) in data.iter().enumerate() {
        let index = item
            .get("index")
            .and_then(Value::as_u64)
            .map_or(position, |i| i as usize);
        let nums = item
            .get("embedding")
            .and_then(Value::as_array)
            .ok_or_else(|| bad("an item without `embedding` numbers"))?;
        let mut vector = Vec::with_capacity(nums.len());
        for n in nums {
            let x = n.as_f64().ok_or_else(|| bad("a non-numeric element"))? as f32;
            if !x.is_finite() {
                return Err(bad("a non-finite element"));
            }
            vector.push(x);
        }
        let slot = slots
            .get_mut(index)
            .ok_or_else(|| bad("index out of range"))?;
        if vector.is_empty() || slot.replace(vector).is_some() {
            return Err(bad("an empty or repeated vector"));
        }
    }
    let vectors: Vec<Vec<f32>> = slots.into_iter().flatten().collect();
    let dim = vectors.first().map_or(0, Vec::len);
    if vectors.len() != expected || vectors.iter().any(|v| v.len() != dim) {
        return Err(bad("vectors of different dimensions"));
    }
    Ok(vectors)
}

/// The body of `response` as JSON, at most `max_bytes`, within `timeout`.
async fn read_json(
    response: &mut reqwest::Response,
    max_bytes: usize,
    timeout: Duration,
) -> Result<Value, ProviderError> {
    let deadline = Instant::now() + timeout;
    let mut body: Vec<u8> = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let chunk = tokio::time::timeout(remaining, response.chunk())
            .await
            .map_err(|_| ProviderError::Transport("embeddings reply timed out".to_string()))?
            .map_err(|e| ProviderError::Transport(e.to_string()))?;
        let Some(chunk) = chunk else { break };
        if body.len() + chunk.len() > max_bytes {
            return Err(ProviderError::Malformed(format!(
                "embeddings reply is larger than {max_bytes} bytes"
            )));
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body)
        .map_err(|e| ProviderError::Malformed(format!("embeddings reply is not JSON: {e}")))
}

impl OpenAiCompat {
    /// One vector per input, in order. Inputs go out in requests of
    /// [`MAX_INPUTS_PER_REQUEST`]; each request retries like a completion does.
    pub(crate) async fn embed_inputs(
        &self,
        model: &str,
        inputs: &[String],
    ) -> Result<Vec<Vec<f32>>, ProviderError> {
        let mut out: Vec<Vec<f32>> = Vec::with_capacity(inputs.len());
        for chunk in inputs.chunks(MAX_INPUTS_PER_REQUEST) {
            out.extend(self.embed_chunk(model, chunk).await?);
        }
        let dim = out.first().map_or(0, Vec::len);
        if out.iter().any(|v| v.len() != dim) {
            return Err(ProviderError::Malformed(
                "embeddings changed dimension between requests".to_string(),
            ));
        }
        Ok(out)
    }

    async fn embed_chunk(
        &self,
        model: &str,
        chunk: &[String],
    ) -> Result<Vec<Vec<f32>>, ProviderError> {
        let url = format!("{}/embeddings", self.cfg.base_url.trim_end_matches('/'));
        let zdr = self.zdr_only() || EMBEDDING_ZDR.try_with(|enabled| *enabled).unwrap_or(false);
        let body =
            crate::request_body::encode(request_body(model, chunk, &self.cfg.base_url, zdr))?;
        let headers = self.request_headers(None);
        let api_key = self.api_key.as_deref();
        let governor = governor_for(&url, api_key, &headers);
        let post = HttpPost {
            label: "embeddings",
            client: &self.client,
            url: &url,
            api_key,
            headers: &headers,
            body: &body,
            stream_idle_secs: self
                .cfg
                .timeouts
                .stream_idle_secs_or(self.defaults.stream_idle_secs),
            effort: Effort::default(),
            backoff_base: self.backoff_base,
            classify: None,
        };
        let mut budget =
            RetryBudget::new(self.cfg.timeouts.max_retries_or(self.defaults.max_retries));
        let started = Instant::now();
        let (mut response, permit) = post_with_retries(&post, &governor, &mut budget)
            .await
            .map_err(|e| e.named(&crate::provider_label(&self.id)))?;
        // Reserve on acceptance: a read error or a policy change during the
        // body must not silently erase the request. Rejected retries cost no row.
        let _ = EMBEDDING_CALLS.try_with(|calls| {
            calls.borrow_mut().push(EmbeddingCall {
                route: ModelRoute::new(&self.id, model),
                usage: Usage::default(),
                duration: started.elapsed(),
            });
        });
        let reply = read_json(&mut response, MAX_REPLY_BYTES, REPLY_READ_TIMEOUT).await?;
        let _ = EMBEDDING_CALLS.try_with(|calls| {
            let mut calls = calls.borrow_mut();
            let Some(call) = calls.last_mut() else { return };
            call.duration = started.elapsed();
            if let Some(model) = reply["model"].as_str().filter(|m| !m.is_empty()) {
                model.clone_into(&mut call.route.model);
            }
            let usage = &reply["usage"];
            // Embeddings have no generated output: total is input.
            call.usage.input_tokens = usage["prompt_tokens"]
                .as_u64()
                .or_else(|| usage["total_tokens"].as_u64())
                .unwrap_or_default();
            call.usage.cache_read_tokens = usage["prompt_tokens_details"]["cached_tokens"]
                .as_u64()
                .unwrap_or_default()
                .min(call.usage.input_tokens);
        });
        permit.record_success();
        parse_reply(&reply, chunk.len())
    }
}

#[cfg(test)]
#[path = "embeddings_tests.rs"]
mod embeddings_tests;
