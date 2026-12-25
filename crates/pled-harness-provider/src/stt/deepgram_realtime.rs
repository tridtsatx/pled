//! Deepgram real-time WebSocket STT client (binary PCM16 16 kHz frames).

use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use super::{
    STT_STREAM_CHANNEL_CAP, SttRequest, SttSession, SttStreamEvent, SttStreamInput,
    WS_FINISH_TIMEOUT, connect_ws, http_to_ws_url, join_transcript,
};
use crate::ProviderError;

pub(crate) async fn start_stream(
    base_url: &str,
    api_key: Option<&str>,
    req: &SttRequest,
) -> Result<SttSession, ProviderError> {
    let mut url = http_to_ws_url(base_url)?;
    let path = format!("{}/listen", url.path().trim_end_matches('/'));
    url.set_path(&path);
    {
        let mut q = url.query_pairs_mut();
        q.clear()
            .append_pair("model", &req.model)
            .append_pair("encoding", "linear16")
            .append_pair("sample_rate", &req.sample_rate.to_string())
            .append_pair("channels", "1")
            .append_pair("interim_results", "true")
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

    let mut ws_req = url
        .as_str()
        .into_client_request()
        .map_err(|err| ProviderError::Config(format!("invalid Deepgram WS request: {err}")))?;
    if let Some(key) = api_key.filter(|k| !k.is_empty()) {
        let val = HeaderValue::from_str(&format!("Token {key}")).map_err(|err| {
            ProviderError::Config(format!("invalid Deepgram token header: {err}"))
        })?;
        ws_req.headers_mut().insert("Authorization", val);
    }

    let mut stream = connect_ws(ws_req).await?;
    let (input_tx, mut input_rx) = mpsc::channel::<SttStreamInput>(STT_STREAM_CHANNEL_CAP);
    let (event_tx, event_rx) = mpsc::channel::<SttStreamEvent>(STT_STREAM_CHANNEL_CAP);

    tokio::spawn(async move {
        let mut committed = String::new();
        let mut interim = String::new();
        let mut finishing = false;
        let finish_deadline = tokio::time::sleep(WS_FINISH_TIMEOUT);
        tokio::pin!(finish_deadline);

        loop {
            tokio::select! {
                cmd = input_rx.recv(), if !finishing => {
                    match cmd {
                        Some(SttStreamInput::Chunk(pcm16)) => {
                            if let Err(err) = stream.send(Message::Binary(pcm16.into())).await {
                                let _ = event_tx.send(SttStreamEvent::Error(format!("Deepgram WS send failed: {err}"))).await;
                                break;
                            }
                        }
                        Some(SttStreamInput::Finish) | None => {
                            finishing = true;
                            finish_deadline.as_mut().reset(tokio::time::Instant::now() + WS_FINISH_TIMEOUT);
                            let close = json!({ "type": "CloseStream" });
                            if let Err(err) = stream.send(Message::Text(close.to_string().into())).await {
                                let _ = event_tx.send(SttStreamEvent::Error(format!("Deepgram CloseStream failed: {err}"))).await;
                                break;
                            }
                        }
                        Some(SttStreamInput::Cancel) => {
                            let _ = stream.send(Message::Close(None)).await;
                            break;
                        }
                    }
                }
                () = &mut finish_deadline, if finishing => {
                    let text = join_transcript(&committed, &interim);
                    let _ = event_tx.send(SttStreamEvent::Final(text)).await;
                    break;
                }
                frame = stream.next() => {
                    match frame {
                        Some(Ok(Message::Text(text))) => {
                            let Ok(val) = serde_json::from_str::<Value>(&text) else {
                                continue;
                            };
                            let kind = val.get("type").and_then(Value::as_str).unwrap_or("");
                            match kind {
                                "Results" => {
                                    let transcript = val
                                        .pointer("/channel/alternatives/0/transcript")
                                        .and_then(Value::as_str)
                                        .map(str::trim)
                                        .unwrap_or("");
                                    let is_final = val
                                        .get("is_final")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false);
                                    if is_final {
                                        if !transcript.is_empty() {
                                            committed = join_transcript(&committed, transcript);
                                        }
                                        interim.clear();
                                    } else {
                                        interim = transcript.to_string();
                                    }
                                    let full = join_transcript(&committed, &interim);
                                    if !full.is_empty() {
                                        let _ = event_tx.send(SttStreamEvent::Partial(full)).await;
                                    }
                                }
                                "Error" | "error" => {
                                    let msg = val
                                        .get("description")
                                        .or_else(|| val.get("message"))
                                        .and_then(Value::as_str)
                                        .unwrap_or("Deepgram streaming error");
                                    let _ = event_tx.send(SttStreamEvent::Error(msg.to_string())).await;
                                    break;
                                }
                                _ => {}
                            }
                        }
                        Some(Ok(Message::Close(_))) | None => {
                            if finishing {
                                let text = join_transcript(&committed, &interim);
                                let _ = event_tx.send(SttStreamEvent::Final(text)).await;
                            }
                            break;
                        }
                        Some(Ok(Message::Ping(payload))) => {
                            let _ = stream.send(Message::Pong(payload)).await;
                        }
                        Some(Ok(_)) => {}
                        Some(Err(err)) => {
                            let _ = event_tx.send(SttStreamEvent::Error(format!("Deepgram WS error: {err}"))).await;
                            break;
                        }
                    }
                }
            }
        }
    });

    Ok(SttSession {
        input: input_tx,
        events: event_rx,
    })
}
