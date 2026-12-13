use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use pled_harness_types::{Effort, ModelConfig, ProviderConfig, ProviderDefaults, StreamEvent};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::*;
use crate::{CompletionRequest, OpenAiCompat, Provider, WaitObserver};

const OPENAI_REJECTS_MAX: &str = "invalid_request_error: Unsupported value: 'reasoning_effort' \
     does not support 'max' with this model. Supported values are: 'low', 'medium', and 'high'.";

fn http400(message: &str) -> ProviderError {
    ProviderError::Http {
        status: 400,
        message: message.to_string(),
    }
}

#[test]
fn a_listed_supported_value_is_preferred() {
    assert_eq!(
        step_down(&http400(OPENAI_REJECTS_MAX), "max", Effort::Max),
        Some(Effort::High)
    );
}

#[test]
fn without_a_list_the_next_rung_down_is_tried() {
    let err = http400("reasoning.effort: invalid value \"max\"");
    assert_eq!(step_down(&err, "max", Effort::Max), Some(Effort::XHigh));
    let err = http400("unknown effort `xhigh`");
    assert_eq!(step_down(&err, "xhigh", Effort::XHigh), Some(Effort::High));
    let err = http400("effort must be one of: low, medium, high; got 'xhigh'");
    assert_eq!(step_down(&err, "xhigh", Effort::XHigh), Some(Effort::High));
}

#[test]
fn other_errors_are_not_effort_rejections() {
    // Not about the effort, or not naming the value that was sent.
    assert_eq!(
        step_down(&http400("Invalid model specified: foo"), "max", Effort::Max),
        None
    );
    assert_eq!(
        step_down(
            &http400("max_tokens is too large for reasoning effort"),
            "max",
            Effort::Max
        ),
        None
    );
    assert_eq!(
        step_down(
            &http400("reasoning_effort 'xhigh' is invalid"),
            "high",
            Effort::High
        ),
        None
    );
    // Not a 400.
    let err = ProviderError::Http {
        status: 500,
        message: "effort 'max' failed".to_string(),
    };
    assert_eq!(step_down(&err, "max", Effort::Max), None);
    // Nothing lower than `low`.
    assert_eq!(
        step_down(&http400("effort 'low' unsupported"), "low", Effort::Low),
        None
    );
}

#[test]
fn ceilings_cap_and_stay_bounded() {
    let ceilings = EffortCeilings::default();
    assert_eq!(ceilings.cap("m", Effort::Max), Effort::Max);
    ceilings.remember("m", Effort::XHigh);
    assert_eq!(ceilings.cap("m", Effort::Max), Effort::XHigh);
    assert_eq!(ceilings.cap("m", Effort::Low), Effort::Low);
    for i in 0..CEILINGS_CAP {
        ceilings.remember(&format!("other-{i}"), Effort::High);
    }
    let len = ceilings.0.lock().map(|m| m.len()).unwrap_or(0);
    assert!(len <= CEILINGS_CAP, "{len}");
}

/// The body of one HTTP request.
async fn read_body(socket: &mut TcpStream) -> String {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = socket.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            return String::new();
        }
        raw.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&raw).to_string();
        let Some(head_end) = text.find("\r\n\r\n") else {
            continue;
        };
        let length = text[..head_end]
            .to_ascii_lowercase()
            .lines()
            .find_map(|l| {
                l.strip_prefix("content-length:")
                    .map(str::trim)
                    .map(str::to_string)
            })
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        if raw.len() >= head_end + 4 + length {
            return text[head_end + 4..].to_string();
        }
    }
}

async fn reply(socket: &mut TcpStream, status: &str, content_type: &str, body: &str) {
    let len = body.len();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}"
    );
    let _ = socket.write_all(response.as_bytes()).await;
    let _ = socket.shutdown().await;
}

const SSE_OK: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";

/// Answers each connection in turn: a 400 rejecting the effort for every value
/// in `rejected`, a short stream otherwise. Returns the efforts it saw.
fn serve(
    listener: TcpListener,
    connections: usize,
    rejected: &'static [&'static str],
) -> tokio::task::JoinHandle<Vec<String>> {
    serve_listing(listener, connections, rejected, false)
}

/// [`serve`], with the 400 listing the accepted values the way the Qwen Token
/// Plan does (`'reasoning_effort' must be one of: 'low', 'high', 'max'`).
fn serve_listing(
    listener: TcpListener,
    connections: usize,
    rejected: &'static [&'static str],
    list_accepted: bool,
) -> tokio::task::JoinHandle<Vec<String>> {
    tokio::spawn(async move {
        let mut seen = Vec::new();
        for _ in 0..connections {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let body: serde_json::Value =
                serde_json::from_str(&read_body(&mut socket).await).unwrap_or_default();
            let effort = body["reasoning_effort"].as_str().unwrap_or("").to_string();
            if rejected.contains(&effort.as_str()) {
                let message = if list_accepted {
                    "'reasoning_effort' must be one of: 'low', 'high', 'max'".to_string()
                } else {
                    format!(
                        "Unsupported value: 'reasoning_effort' does not support '{effort}' with this model."
                    )
                };
                let error = json!({"error": {
                    "message": message,
                    "type": "invalid_request_error",
                    "param": "reasoning_effort",
                }})
                .to_string();
                reply(&mut socket, "400 Bad Request", "application/json", &error).await;
            } else {
                reply(&mut socket, "200 OK", "text/event-stream", SSE_OK).await;
            }
            seen.push(effort);
        }
        seen
    })
}

fn provider(port: u16) -> OpenAiCompat {
    provider_as("bubna", "anthropic/claude-opus-5-5", port)
}

fn provider_as(id: &str, model: &str, port: u16) -> OpenAiCompat {
    let cfg = ProviderConfig {
        base_url: format!("http://127.0.0.1:{port}"),
        catalog: false,
        models: vec![ModelConfig {
            id: model.to_string(),
            reasoning: Some(true),
            ..Default::default()
        }],
        ..Default::default()
    };
    OpenAiCompat::new(id, cfg, ProviderDefaults::default(), None, BTreeMap::new())
        .expect("provider builds")
        .with_backoff_base(Duration::from_millis(1))
}

fn request(notices: &Arc<Mutex<Vec<String>>>) -> CompletionRequest {
    let sink = Arc::clone(notices);
    CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: "anthropic/claude-opus-5-5".to_string(),
        system_static: String::new(),
        system_dynamic: String::new(),
        messages: vec![],
        tools: vec![],
        effort: Some(Effort::Max),
        max_output_tokens: None,
        cache_key: None,
        wait_observer: WaitObserver::with_notices(
            |_| {},
            move |text| sink.lock().unwrap().push(text),
        ),
    }
}

async fn drain(provider: &OpenAiCompat, req: CompletionRequest) -> Result<(), ProviderError> {
    let mut stream = provider.complete(req).await?;
    while let Some(event) = stream.next().await {
        if matches!(event?, StreamEvent::MessageEnd { .. }) {
            break;
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_rejected_level_is_stepped_down_once_and_remembered() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = serve(listener, 3, &["max"]);
    let provider = provider(port);
    let notices = Arc::new(Mutex::new(Vec::new()));

    drain(&provider, request(&notices))
        .await
        .expect("retried at xhigh");
    // The next request goes out at the remembered level, and says nothing.
    drain(&provider, request(&notices))
        .await
        .expect("straight at xhigh");

    assert_eq!(server.await.unwrap(), ["max", "xhigh", "xhigh"]);
    assert_eq!(
        *notices.lock().unwrap(),
        ["bubna rejected effort `max`; using `xhigh`"]
    );
}

#[tokio::test]
async fn a_second_rejection_is_the_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = serve(listener, 2, &["max", "xhigh"]);
    let provider = provider(port);
    let notices = Arc::new(Mutex::new(Vec::new()));

    let err = drain(&provider, request(&notices))
        .await
        .expect_err("no loop");
    assert!(
        matches!(err, ProviderError::Http { status: 400, .. }),
        "{err}"
    );
    assert!(err.to_string().contains("'xhigh'"), "{err}");
    assert_eq!(server.await.unwrap(), ["max", "xhigh"]);
    assert!(notices.lock().unwrap().is_empty());
}

#[test]
fn a_listed_ladder_is_read_whole_without_naming_the_sent_value() {
    let err = http400("'reasoning_effort' must be one of: 'low', 'high', 'max'");
    assert_eq!(
        accepted_levels(&err, "xhigh"),
        Some(vec![Effort::Low, Effort::High, Effort::Max])
    );
    // A list that holds the sent value is a complaint about something else.
    let err = http400("effort must be one of: low, medium, high; got 'high'");
    assert_eq!(accepted_levels(&err, "high"), None);
    assert_eq!(
        accepted_levels(&http400("Invalid model specified: foo"), "max"),
        None
    );
}

#[tokio::test]
async fn a_listed_ladder_is_learned_and_applied_before_the_next_request() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    // Rejects xhigh and medium; accepts low, high, max.
    let server = serve_listing(listener, 3, &["xhigh", "medium"], true);
    // Its own provider id and model: the learned ladders are process-wide.
    let provider = provider_as("learner", "glm-learned", port);
    let notices = Arc::new(Mutex::new(Vec::new()));

    let mut first = request(&notices);
    first.model = "glm-learned".to_string();
    first.effort = Some(Effort::XHigh);
    drain(&provider, first).await.expect("retried at high");
    assert_eq!(
        crate::learned_efforts::global().get("learner", "glm-learned"),
        Some(vec![Effort::Low, Effort::High, Effort::Max])
    );
    // `medium` would be a 400; the learned ladder sends `low` straight away.
    let mut second = request(&notices);
    second.model = "glm-learned".to_string();
    second.effort = Some(Effort::Medium);
    drain(&provider, second)
        .await
        .expect("clamped to the ladder");

    assert_eq!(server.await.unwrap(), ["xhigh", "high", "low"]);
}
