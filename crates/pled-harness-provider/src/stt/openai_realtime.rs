//! OpenAI Realtime WebSocket transcription client (`intent=transcription`, PCM16 24 kHz).

use base64::Engine as _;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use super::audio::resample_pcm16_16k_to_24k;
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
    let path = format!("{}/realtime", url.path().trim_end_matches('/'));
    url.set_path(&path);
    url.set_query(Some("intent=transcription"));

    let mut ws_req = url
        .as_str()
        .into_client_request()
        .map_err(|err| ProviderError::Config(format!("invalid OpenAI realtime request: {err}")))?;
    if let Some(key) = api_key.filter(|k| !k.is_empty()) {
        let val = HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|err| ProviderError::Config(format!("invalid API key header: {err}")))?;
        ws_req.headers_mut().insert("Authorization", val);
    }
    ws_req
        .headers_mut()
        .insert("OpenAI-Beta", HeaderValue::from_static("realtime=v1"));

    let mut stream = connect_ws(ws_req).await?;

    let mut transcription = json!({ "model": req.model });
    if let Some(lang) = req
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        transcription["language"] = Value::String(lang.to_string());
    }
    if let Some(prompt) = req
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        transcription["prompt"] = Value::String(prompt.to_string());
    }
    let session_update = json!({
        "type": "session.update",
        "session": {
            "type": "transcription",
            "audio": {
                "input": {
                    "format": { "type": "audio/pcm", "rate": 24000 },
                    "transcription": transcription,
                    "turn_detection": Value::Null,
                }
            }
        }
    });
    stream
        .send(Message::Text(session_update.to_string().into()))
        .await
        .map_err(|err| ProviderError::Transport(format!("failed to send session.update: {err}")))?;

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
                            let pcm24 = resample_pcm16_16k_to_24k(&pcm16);
                            let b64 = base64::engine::general_purpose::STANDARD.encode(pcm24);
                            let msg = json!({
                                "type": "input_audio_buffer.append",
                                "audio": b64,
                            });
                            if let Err(err) = stream.send(Message::Text(msg.to_string().into())).await {
                                let _ = event_tx.send(SttStreamEvent::Error(format!("OpenAI WS send failed: {err}"))).await;
                                break;
                            }
                        }
                        Some(SttStreamInput::Finish) | None => {
                            finishing = true;
                            finish_deadline.as_mut().reset(tokio::time::Instant::now() + WS_FINISH_TIMEOUT);
                            let commit = json!({ "type": "input_audio_buffer.commit" });
                            if let Err(err) = stream.send(Message::Text(commit.to_string().into())).await {
                                let _ = event_tx.send(SttStreamEvent::Error(format!("OpenAI WS commit failed: {err}"))).await;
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
                                "conversation.item.input_audio_transcription.delta" => {
                                    if let Some(delta) = val.get("delta").and_then(Value::as_str) {
                                        interim.push_str(delta);
                                        let full = join_transcript(&committed, &interim);
                                        let _ = event_tx.send(SttStreamEvent::Partial(full)).await;
                                    }
                                }
                                "conversation.item.input_audio_transcription.completed" => {
                                    let transcript = val
                                        .get("transcript")
                                        .and_then(Value::as_str)
                                        .map(str::trim)
                                        .unwrap_or("");
                                    if !transcript.is_empty() {
                                        committed = join_transcript(&committed, transcript);
                                    } else if !interim.trim().is_empty() {
                                        committed = join_transcript(&committed, &interim);
                                    }
                                    interim.clear();
                                    let _ = event_tx.send(SttStreamEvent::Partial(committed.clone())).await;
                                    if finishing {
                                        let _ = event_tx.send(SttStreamEvent::Final(committed)).await;
                                        break;
                                    }
                                }
                                "error" => {
                                    let msg = val
                                        .pointer("/error/message")
                                        .and_then(Value::as_str)
                                        .unwrap_or("OpenAI realtime error");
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
                            let _ = event_tx.send(SttStreamEvent::Error(format!("OpenAI WS error: {err}"))).await;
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
