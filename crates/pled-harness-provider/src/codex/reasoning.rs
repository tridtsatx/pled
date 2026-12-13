//! Core keeps one opaque signature per assistant message. A Responses step can
//! interleave several encrypted reasoning items with text and parallel calls.

use pled_harness_types::StreamEvent;
use serde_json::Value;

pub(crate) const TAG: &str = "codex1:";

/// Bind ciphertext to the actual origin (without credentials) and requested
/// model, not the possibly dated model snapshot returned in the SSE stream.
pub(super) fn scope(url: &str, model: &str) -> Option<String> {
    let origin = reqwest::Url::parse(url)
        .ok()?
        .origin()
        .ascii_serialization();
    Some(format!("{TAG}{origin}/{model}\n"))
}

#[derive(Default)]
pub(super) struct Reasoning {
    signature: String,
    count: usize,
}

impl Reasoning {
    pub(super) fn new(url: &str, model: &str) -> Self {
        Self {
            signature: scope(url, model).unwrap_or_default(),
            count: 0,
        }
    }

    pub(super) fn record(&mut self, index: Option<usize>, item: &Value) {
        if item["type"] != "reasoning" || self.signature.is_empty() {
            return;
        }
        let Some(encrypted) = item["encrypted_content"].as_str().filter(|s| !s.is_empty()) else {
            return;
        };
        let id = item["id"].as_str().filter(|id| id.starts_with("rs_"));
        let summary = item["summary"].as_array().map_or(&[][..], Vec::as_slice);
        // One JSON record per line: no second copy of the accumulated payload
        // at stream end, and no response-only fields or plaintext reasoning.
        let record = (index.unwrap_or(self.count), id, summary, encrypted);
        if let Ok(line) = serde_json::to_string(&record)
            && self.signature.len() + line.len() < crate::sse::MAX_SSE_BUFFER_BYTES
        {
            self.signature.push_str(&line);
            self.signature.push('\n');
            self.count += 1;
        }
    }

    pub(super) fn finish(&mut self, output: &[Value]) -> Option<StreamEvent> {
        // Some endpoints only supply items in the terminal response. Never
        // replay both it and the preceding output_item.done events.
        if self.count == 0 {
            for (index, item) in output.iter().enumerate() {
                self.record(Some(index), item);
            }
        }
        if self.count == 0 {
            return None;
        }
        self.count = 0;
        Some(StreamEvent::ReasoningSignature {
            signature: std::mem::take(&mut self.signature),
            kind: None,
        })
    }
}

pub(super) fn replay(signature: &str, scope: &str, start: usize, input: &mut Vec<Value>) {
    let Some(records) = signature.strip_prefix(scope) else {
        return;
    };
    type Record = (usize, Option<String>, Vec<Value>, String);
    for line in records.lines() {
        let Ok((index, id, summary, encrypted)) = serde_json::from_str::<Record>(line) else {
            continue;
        };
        let mut item = serde_json::json!({"type": "reasoning"});
        if let Some(id) = id {
            item["id"] = Value::String(id);
        }
        item["summary"] = Value::Array(summary);
        item["encrypted_content"] = Value::String(encrypted);
        input.insert(start + index.min(input.len() - start), item);
    }
}
