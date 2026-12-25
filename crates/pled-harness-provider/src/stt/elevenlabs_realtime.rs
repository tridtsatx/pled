//! ElevenLabs Scribe real-time WebSocket STT client.

use base64::Engine as _;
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

pub(crate) fn realtime_model_id(model: &str) -> &str {
    match model {
        "scribe_v2" | "scribe_v1" => "scribe_v2_realtime",
        other => other,
    }
}

pub(crate) async fn start_stream(
    base_url: &str,
    api_key: Option<&str>,
    req: &SttRequest,
) -> Result<SttSession, ProviderError> {
    let mut url = http_to_ws_url(base_url)?;
    let path = format!(
        "{}/speech-to-text/realtime",
        url.path().trim_end_matches('/')
    );
    url.set_path(&path);
    {
        let mut q = url.query_pairs_mut();
        q.clear()
            .append_pair("model_id", realtime_model_id(&req.model))
            .append_pair("audio_format", "pcm_16000")
            .append_pair("commit_strategy", "vad");
        if let Some(lang) = req
            .language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            q.append_pair("language_code", lang);
        }
    }

    let mut ws_req = url
        .as_str()
        .into_client_request()
        .map_err(|err| ProviderError::Config(format!("invalid ElevenLabs WS request: {err}")))?;
    if let Some(key) = api_key.filter(|k| !k.is_empty()) {
        let val = HeaderValue::from_str(key)
            .map_err(|err| ProviderError::Config(format!("invalid xi-api-key header: {err}")))?;
        ws_req.headers_mut().insert("xi-api-key", val);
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
                            let b64 = base64::engine::general_purpose::STANDARD.encode(pcm16);
                            let msg = json!({
                                "message_type": "input_audio_chunk",
                                "audio_base_64": b64,
                                "commit": false,
                                "sample_rate": 16000,
                            });
                            if let Err(err) = stream.send(Message::Text(msg.to_string().into())).await {
                                let _ = event_tx.send(SttStreamEvent::Error(format!("ElevenLabs WS send failed: {err}"))).await;
                                break;
                            }
                        }
                        Some(SttStreamInput::Finish) | None => {
                            finishing = true;
                            finish_deadline.as_mut().reset(tokio::time::Instant::now() + WS_FINISH_TIMEOUT);
                            let commit = json!({
                                "message_type": "input_audio_chunk",
                                "audio_base_64": "",
                                "commit": true,
                                "sample_rate": 16000,
                            });
                            if let Err(err) = stream.send(Message::Text(commit.to_string().into())).await {
                                let _ = event_tx.send(SttStreamEvent::Error(format!("ElevenLabs WS commit failed: {err}"))).await;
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
                            let kind = val.get("message_type").and_then(Value::as_str).unwrap_or("");
                            match kind {
                                "partial_transcript" => {
                                    interim = val
                                        .get("text")
                                        .and_then(Value::as_str)
                                        .map(str::trim)
                                        .unwrap_or("")
                                        .to_string();
                                    let full = join_transcript(&committed, &interim);
                                    if !full.is_empty() {
                                        let _ = event_tx.send(SttStreamEvent::Partial(full)).await;
                                    }
                                }
                                "committed_transcript" | "committed_transcript_with_timestamps" => {
                                    let part = val
                                        .get("text")
                                        .and_then(Value::as_str)
                                        .map(str::trim)
                                        .unwrap_or("");
                                    if !part.is_empty() {
                                        committed = join_transcript(&committed, part);
                                    }
                                    interim.clear();
                                    let _ = event_tx.send(SttStreamEvent::Partial(committed.clone())).await;
                                    if finishing {
                                        let _ = event_tx.send(SttStreamEvent::Final(committed)).await;
                                        break;
                                    }
                                }
                                "error" | "auth_error" | "quota_exceeded" | "input_error" => {
                                    let msg = val
                                        .get("error")
                                        .or_else(|| val.get("message"))
                                        .and_then(Value::as_str)
                                        .unwrap_or("ElevenLabs streaming error");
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
                            let _ = event_tx.send(SttStreamEvent::Error(format!("ElevenLabs WS error: {err}"))).await;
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
