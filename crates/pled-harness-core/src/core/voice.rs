//! Connection-scoped voice input / speech-to-text stream handling (`Request::Voice*`).
//!
//! Each daemon connection owns one [`VoiceScope`] (at most one active stream at a time).
//! Transcript and error events are emitted strictly via the caller-provided callback so
//! they never leak to other connections through `core.emit_global`. Dropping the scope
//! cancels any active stream and drops its buffered audio immediately.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use pled_harness_provider::{Provider, SttRequest, SttStreamEvent, SttStreamInput};
use pled_harness_types::{
    Event, Reply, Request, VOICE_CHUNK_MAX_B64_BYTES, VOICE_CHUNK_MAX_RAW_BYTES,
    VOICE_MAX_AUDIO_BYTES, VOICE_SAMPLE_RATE, VoiceStreamMode, ZdrMode,
};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use super::Core;

const WS_FINISH_WAIT: Duration = Duration::from_secs(15);
const BATCH_TRANSCRIBE_WAIT: Duration = Duration::from_secs(45);

struct ActiveVoice {
    stream_id: String,
    model_route: String,
    model_id: String,
    language: Option<String>,
    prompt: Option<String>,
    provider: Arc<dyn Provider>,
    stream_tx: Option<mpsc::Sender<SttStreamInput>>,
    final_rx: Option<oneshot::Receiver<Result<String, String>>>,
    forward_task: Option<JoinHandle<()>>,
    audio: Vec<u8>,
    total_bytes: usize,
}

impl ActiveVoice {
    fn shutdown(&mut self) {
        if let Some(tx) = self.stream_tx.take() {
            let _ = tx.try_send(SttStreamInput::Cancel);
        }
        if let Some(task) = self.forward_task.take() {
            task.abort();
        }
        self.audio.clear();
    }

    fn abort(mut self) {
        self.shutdown();
    }
}

impl Drop for ActiveVoice {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Default)]
enum VoiceSlot {
    #[default]
    Idle,
    Starting,
    Active(ActiveVoice),
}

impl VoiceSlot {
    fn active_ref(&self) -> Option<&ActiveVoice> {
        match self {
            Self::Active(active) => Some(active),
            _ => None,
        }
    }

    fn active_mut(&mut self) -> Option<&mut ActiveVoice> {
        match self {
            Self::Active(active) => Some(active),
            _ => None,
        }
    }

    fn take_active(&mut self) -> Option<ActiveVoice> {
        if matches!(self, Self::Active(_))
            && let Self::Active(active) = std::mem::replace(self, Self::Idle)
        {
            Some(active)
        } else {
            None
        }
    }
}

/// Reverts `VoiceSlot::Starting` back to `Idle` if `voice_start` returns early or is cancelled.
struct StartingGuard {
    scope: Arc<VoiceScope>,
    disarmed: bool,
}

impl Drop for StartingGuard {
    fn drop(&mut self) {
        if !self.disarmed {
            let mut guard = self.scope.lock();
            if matches!(*guard, VoiceSlot::Starting) {
                *guard = VoiceSlot::Idle;
            }
        }
    }
}

/// Per-connection voice session holder (cap: 1 active stream).
#[derive(Default)]
pub struct VoiceScope {
    active: Mutex<VoiceSlot>,
}

impl VoiceScope {
    fn lock(&self) -> std::sync::MutexGuard<'_, VoiceSlot> {
        self.active.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Drop for VoiceScope {
    fn drop(&mut self) {
        if let Some(active) = self
            .active
            .get_mut()
            .unwrap_or_else(|p| p.into_inner())
            .take_active()
        {
            active.abort();
        }
    }
}

/// Callback invoked for connection-scoped voice events (`seq = 0`).
pub type VoiceEventSink = Arc<dyn Fn(Event) + Send + Sync>;

impl Core {
    /// Create a fresh connection-scoped voice state holder.
    pub fn voice_scope(&self) -> Arc<VoiceScope> {
        Arc::new(VoiceScope::default())
    }

    /// Handle one `Request::Voice*` bound to `scope`.
    pub async fn handle_voice(
        &self,
        scope: &Arc<VoiceScope>,
        request: Request,
        emit: VoiceEventSink,
    ) -> Reply {
        match request {
            Request::VoiceStart {
                model,
                language,
                prompt,
                mode,
            } => {
                self.voice_start(scope, model, language, prompt, mode, emit)
                    .await
            }
            Request::VoiceChunk {
                stream_id,
                pcm_base64,
            } => self.voice_chunk(scope, &stream_id, &pcm_base64).await,
            Request::VoiceFinish { stream_id } => self.voice_finish(scope, &stream_id).await,
            Request::VoiceCancel { stream_id } => {
                let removed = {
                    let mut guard = scope.lock();
                    if guard.active_ref().is_some_and(|a| a.stream_id == stream_id) {
                        guard.take_active()
                    } else {
                        None
                    }
                };
                if let Some(active) = removed {
                    active.abort();
                }
                Reply::Ok
            }
            _ => Reply::Error {
                message: "not a voice request".to_owned(),
            },
        }
    }

    async fn voice_start(
        &self,
        scope: &Arc<VoiceScope>,
        model: Option<String>,
        language: Option<String>,
        prompt: Option<String>,
        requested_mode: VoiceStreamMode,
        emit: VoiceEventSink,
    ) -> Reply {
        {
            let mut guard = scope.lock();
            if !matches!(*guard, VoiceSlot::Idle) {
                return Reply::Error {
                    message: "a voice stream is already active on this connection".to_owned(),
                };
            }
            *guard = VoiceSlot::Starting;
        }
        let mut starting_guard = StartingGuard {
            scope: Arc::clone(scope),
            disarmed: false,
        };

        let cfg = self.config();
        let configured_model = cfg.voice.model.clone();
        let resolved_lang = language
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| cfg.voice.language.clone());
        let resolved_prompt = prompt
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let stt_route = match self
            .providers()
            .resolve_stt_route(model.as_deref(), configured_model.as_deref())
            .await
        {
            Ok(r) => r,
            Err(err) => {
                return Reply::Error {
                    message: err.to_string(),
                };
            }
        };
        if cfg.zdr == ZdrMode::Always && self.providers().route_zdr(&stt_route.route) != Some(true)
        {
            return Reply::Error {
                message: format!(
                    "zdr_blocked: STT model '{}' is not known to be zero-data-retention and zdr = \"always\" is enabled",
                    stt_route.route
                ),
            };
        }

        let stream_id = pled_harness_types::SessionId::generate()
            .as_str()
            .to_owned();
        let model_route = stt_route.route.to_string();
        let model_id = stt_route.route.model.clone();
        let provider = stt_route.provider;

        let wants_stream = matches!(
            requested_mode,
            VoiceStreamMode::Auto | VoiceStreamMode::Streaming
        );
        let can_stream = provider.supports_stt_stream(&model_id);

        if requested_mode == VoiceStreamMode::Streaming && !can_stream {
            return Reply::Error {
                message: format!("model '{model_route}' does not support streaming transcription"),
            };
        }

        let mut actual_mode = VoiceStreamMode::Batch;
        let mut stream_tx = None;
        let mut final_rx = None;
        let mut forward_task = None;

        if wants_stream && can_stream {
            let start_req = SttRequest {
                model: model_id.clone(),
                pcm16: Vec::new(),
                sample_rate: VOICE_SAMPLE_RATE,
                language: resolved_lang.clone(),
                prompt: resolved_prompt.clone(),
            };
            match provider.start_stt_stream(start_req).await {
                Ok(mut session) => {
                    actual_mode = VoiceStreamMode::Streaming;
                    stream_tx = Some(session.input);
                    let (done_tx, done_rx) = oneshot::channel();
                    final_rx = Some(done_rx);
                    let ev_stream_id = stream_id.clone();
                    forward_task = Some(tokio::spawn(async move {
                        let mut done_tx = Some(done_tx);
                        let mut last_partial = String::new();
                        while let Some(ev) = session.events.recv().await {
                            match ev {
                                SttStreamEvent::Partial(text) => {
                                    last_partial = text.clone();
                                    emit(Event::VoiceTranscript {
                                        stream_id: ev_stream_id.clone(),
                                        text,
                                        is_final: false,
                                    });
                                }
                                SttStreamEvent::Final(text) => {
                                    let final_text = if text.is_empty() {
                                        last_partial.clone()
                                    } else {
                                        text
                                    };
                                    emit(Event::VoiceTranscript {
                                        stream_id: ev_stream_id.clone(),
                                        text: final_text.clone(),
                                        is_final: true,
                                    });
                                    if let Some(tx) = done_tx.take() {
                                        let _ = tx.send(Ok(final_text));
                                    }
                                    return;
                                }
                                SttStreamEvent::Error(message) => {
                                    emit(Event::VoiceError {
                                        stream_id: ev_stream_id.clone(),
                                        message: message.clone(),
                                    });
                                    if let Some(tx) = done_tx.take() {
                                        let _ = tx.send(Err(message));
                                    }
                                    return;
                                }
                            }
                        }
                        if let Some(tx) = done_tx.take() {
                            let _ = tx.send(Ok(last_partial));
                        }
                    }));
                }
                Err(err) => {
                    if requested_mode == VoiceStreamMode::Streaming {
                        return Reply::Error {
                            message: format!("{model_route}: {err}"),
                        };
                    }
                    log::warn!(
                        "STT streaming failed for {model_route}, falling back to batch: {err}"
                    );
                }
            }
        }

        let active = ActiveVoice {
            stream_id: stream_id.clone(),
            model_route: model_route.clone(),
            model_id,
            language: resolved_lang,
            prompt: resolved_prompt,
            provider,
            stream_tx,
            final_rx,
            forward_task,
            audio: Vec::new(),
            total_bytes: 0,
        };
        *scope.lock() = VoiceSlot::Active(active);
        starting_guard.disarmed = true;

        Reply::VoiceStarted {
            stream_id,
            mode: actual_mode,
            model: model_route,
            sample_rate: VOICE_SAMPLE_RATE,
        }
    }

    async fn voice_chunk(&self, scope: &Arc<VoiceScope>, stream_id: &str, pcm_b64: &str) -> Reply {
        if pcm_b64.len() > VOICE_CHUNK_MAX_B64_BYTES {
            return Reply::Error {
                message: format!(
                    "voice chunk of {} base64 bytes exceeds {VOICE_CHUNK_MAX_B64_BYTES}",
                    pcm_b64.len()
                ),
            };
        }
        let bytes = match base64::engine::general_purpose::STANDARD.decode(pcm_b64) {
            Ok(b) => b,
            Err(err) => {
                return Reply::Error {
                    message: format!("invalid voice chunk base64: {err}"),
                };
            }
        };
        if bytes.len() > VOICE_CHUNK_MAX_RAW_BYTES {
            return Reply::Error {
                message: format!(
                    "voice chunk of {} bytes exceeds {VOICE_CHUNK_MAX_RAW_BYTES}",
                    bytes.len()
                ),
            };
        }
        if !bytes.len().is_multiple_of(2) {
            return Reply::Error {
                message: "voice chunk PCM16 byte length must be even".to_owned(),
            };
        }

        let forward_tx = {
            let mut guard = scope.lock();
            let Some(active) = guard.active_mut().filter(|a| a.stream_id == stream_id) else {
                return Reply::Error {
                    message: format!("unknown voice stream '{stream_id}'"),
                };
            };
            if active.total_bytes.saturating_add(bytes.len()) > VOICE_MAX_AUDIO_BYTES {
                return Reply::Error {
                    message: "voice recording exceeded maximum audio limit".to_owned(),
                };
            }
            active.total_bytes += bytes.len();
            if let Some(tx) = &active.stream_tx {
                Some(tx.clone())
            } else {
                active.audio.extend_from_slice(&bytes);
                None
            }
        };

        if let Some(tx) = forward_tx
            && tx.send(SttStreamInput::Chunk(bytes)).await.is_err()
        {
            return Reply::Error {
                message: "STT streaming session closed unexpectedly".to_owned(),
            };
        }
        Reply::Ok
    }

    async fn voice_finish(&self, scope: &Arc<VoiceScope>, stream_id: &str) -> Reply {
        let active = {
            let mut guard = scope.lock();
            if guard.active_ref().is_some_and(|a| a.stream_id == stream_id) {
                guard.take_active()
            } else {
                None
            }
        };
        let Some(mut active) = active else {
            return Reply::Error {
                message: format!("unknown voice stream '{stream_id}'"),
            };
        };

        if let Some(tx) = active.stream_tx.take() {
            let _ = tx.send(SttStreamInput::Finish).await;
            let result = if let Some(rx) = active.final_rx.take() {
                match tokio::time::timeout(WS_FINISH_WAIT, rx).await {
                    Ok(Ok(res)) => res,
                    Ok(Err(_)) => Err("STT streaming task ended unexpectedly".to_owned()),
                    Err(_) => Err(format!(
                        "STT streaming finish timed out after {}s",
                        WS_FINISH_WAIT.as_secs()
                    )),
                }
            } else {
                Err("STT streaming receiver missing".to_owned())
            };
            if let Some(task) = active.forward_task.take() {
                task.abort();
            }
            return match result {
                Ok(text) => Reply::VoiceFinished {
                    stream_id: std::mem::take(&mut active.stream_id),
                    text: text.trim().to_string(),
                    model: std::mem::take(&mut active.model_route),
                },
                Err(message) => Reply::Error { message },
            };
        }

        if active.audio.is_empty() {
            return Reply::VoiceFinished {
                stream_id: std::mem::take(&mut active.stream_id),
                text: String::new(),
                model: std::mem::take(&mut active.model_route),
            };
        }

        let stream_id = std::mem::take(&mut active.stream_id);
        let model_route = std::mem::take(&mut active.model_route);
        let req = SttRequest {
            model: std::mem::take(&mut active.model_id),
            pcm16: std::mem::take(&mut active.audio),
            sample_rate: VOICE_SAMPLE_RATE,
            language: active.language.take(),
            prompt: active.prompt.take(),
        };
        match tokio::time::timeout(BATCH_TRANSCRIBE_WAIT, active.provider.transcribe(req)).await {
            Ok(Ok(text)) => Reply::VoiceFinished {
                stream_id,
                text: text.trim().to_string(),
                model: model_route,
            },
            Ok(Err(err)) => Reply::Error {
                message: format!("{model_route}: {err}"),
            },
            Err(_) => Reply::Error {
                message: format!(
                    "{model_route}: STT transcription timed out after {}s",
                    BATCH_TRANSCRIBE_WAIT.as_secs()
                ),
            },
        }
    }
}

#[cfg(test)]
#[path = "voice_tests.rs"]
mod voice_tests;
