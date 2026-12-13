//! Isolated Claude Code Agent SDK control protocol helpers.
//!
//! Claude Code's stdin/stdout `control_request` / `control_response` protocol is
//! semi-internal, so all wire shapes live in this single module.
//!
//! Wire shapes:
//! - Interrupt:
//!   `{"type":"control_request","request_id":"<uuid>","request":{"subtype":"interrupt"}}`
//! - Set model:
//!   `{"type":"control_request","request_id":"<uuid>","request":{"subtype":"set_model","model":"<id>"}}`
//! - Response:
//!   `{"type":"control_response","response":{"subtype":"success"|"error","request_id":"<uuid>",...}}`

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde_json::Value;

static REQ_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Generate a UUIDv4-shaped request id without requiring the `uuid` crate.
pub(crate) fn next_request_id() -> String {
    let seq = REQ_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = u64::from(std::process::id());
    let hi = mix_u64(seq, pid);
    let lo = mix_u64(hi, seq.wrapping_mul(0x9e37_79b9_7f4a_7c15));

    let a = (hi >> 32) as u32;
    let b = ((hi >> 16) & 0xffff) as u16;
    let c = ((hi & 0x0fff) as u16) | 0x4000;
    let d = (((lo >> 48) as u16) & 0x3fff) | 0x8000;
    let e = lo & 0x0000_ffff_ffff_ffff;
    format!("{a:08x}-{b:04x}-{c:04x}-{d:04x}-{e:012x}")
}

fn mix_u64(a: u64, b: u64) -> u64 {
    let state = RandomState::new();
    let mut hasher = state.build_hasher();
    hasher.write_u64(a);
    hasher.write_u64(b);
    hasher.finish()
}

#[derive(Serialize)]
struct ControlEnvelope<'a, R: Serialize> {
    #[serde(rename = "type")]
    kind: &'static str,
    request_id: &'a str,
    request: R,
}

#[derive(Serialize)]
struct InterruptBody {
    subtype: &'static str,
}

#[derive(Serialize)]
struct SetModelBody<'a> {
    subtype: &'static str,
    model: &'a str,
}

/// Build an `interrupt` control request line (without trailing newline) and its `request_id`.
pub(crate) fn build_interrupt_request() -> (String, String) {
    let request_id = next_request_id();
    let envelope = ControlEnvelope {
        kind: "control_request",
        request_id: &request_id,
        request: InterruptBody {
            subtype: "interrupt",
        },
    };
    let line = serde_json::to_string(&envelope).unwrap_or_else(|_| {
        format!(
            r#"{{"type":"control_request","request_id":"{request_id}","request":{{"subtype":"interrupt"}}}}"#
        )
    });
    (request_id, line)
}

/// Build a `set_model` control request line (without trailing newline) and its `request_id`.
pub(crate) fn build_set_model_request(model: &str) -> Result<(String, String), serde_json::Error> {
    let request_id = next_request_id();
    let envelope = ControlEnvelope {
        kind: "control_request",
        request_id: &request_id,
        request: SetModelBody {
            subtype: "set_model",
            model,
        },
    };
    let line = serde_json::to_string(&envelope)?;
    Ok((request_id, line))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ControlResponse {
    Success { request_id: String },
    Error { request_id: String, message: String },
}

/// Parse a stdout JSON object if it is a `control_response`.
pub(crate) fn parse_control_response(value: &Value) -> Option<ControlResponse> {
    if value.get("type").and_then(Value::as_str) != Some("control_response") {
        return None;
    }
    let resp = value.get("response")?;
    let request_id = resp
        .get("request_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    match resp.get("subtype").and_then(Value::as_str) {
        Some("success") => Some(ControlResponse::Success { request_id }),
        Some("error") => {
            let message = resp
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("control request failed")
                .to_string();
            Some(ControlResponse::Error {
                request_id,
                message,
            })
        }
        other => {
            let label = other.unwrap_or("unknown");
            Some(ControlResponse::Error {
                request_id,
                message: format!("unexpected control_response subtype: {label}"),
            })
        }
    }
}
