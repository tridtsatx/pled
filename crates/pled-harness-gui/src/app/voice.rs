//! Voice input state machine and daemon RPC orchestration for [`AppModel`].

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use base64::Engine as _;
use gpui::Context;
use pled_harness_client::{Client, ClientError};
use pled_harness_i18n::t;
use pled_harness_types::{Event, Reply, Request, ToastLevel, VoiceStreamMode, VoiceTransportMode};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::voice::{CaptureChunk, CaptureHandle, VOICE_METER_BARS, VoiceState, VoiceTrigger};

use super::hooks::{GuiBg, GuiBgResponse};
use super::{AppModel, AppUpdate};

const MIN_RECORDING_ELAPSED: Duration = Duration::from_millis(150);
const VOICE_FINISH_TIMEOUT: Duration = Duration::from_secs(60);
const CAPTURE_CHANNEL_CAP: usize = 64;

/// Payload carried when both `VoiceStart` and local microphone capture succeeded.
pub struct VoiceReadyPayload {
    pub stream_id: String,
    pub mode: VoiceStreamMode,
    pub model: String,
    pub capture: CaptureHandle,
    pub forward_task: JoinHandle<()>,
}

/// Reason a voice recording failed to start.
pub enum VoiceStartFailure {
    Start(String),
    Mic(String),
}

fn non_empty(value: &Option<String>) -> Option<String> {
    value.clone().filter(|s| !s.trim().is_empty())
}

fn reply_error_message(res: Result<Reply, ClientError>) -> String {
    match res {
        Ok(Reply::Error { message }) => message,
        Ok(_) => t!("shell-error-unexpected-daemon-reply"),
        Err(err) => err.to_string(),
    }
}

fn send_voice_start_err(
    bg_tx: &mpsc::UnboundedSender<GuiBg>,
    trigger: VoiceTrigger,
    failure: VoiceStartFailure,
) {
    let _ = bg_tx.send(GuiBg::Frontend(GuiBgResponse::VoiceReady {
        trigger,
        result: Err(failure),
    }));
}

fn stop_and_drop_capture(rt: &tokio::runtime::Handle, capture: Option<CaptureHandle>) {
    if let Some(handle) = capture {
        handle.signal_stop();
        rt.spawn_blocking(move || drop(handle));
    }
}

/// Transcript update forwarded to the composer's active voice span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoiceTranscriptUpdate {
    Partial(String),
    Final { text: String, auto_send: bool },
    Cancel,
}

fn send_cancel(
    rt: &tokio::runtime::Handle,
    client: Option<std::sync::Arc<Client>>,
    stream_id: String,
) {
    if let Some(client) = client {
        rt.spawn(async move {
            let _ = client.request(Request::VoiceCancel { stream_id }).await;
        });
    }
}

fn emit_voice(cx: &mut Context<AppModel>, voice: bool, transcript: Option<VoiceTranscriptUpdate>) {
    cx.emit(AppUpdate {
        voice,
        voice_transcript: transcript,
        ..AppUpdate::default()
    });
    cx.notify();
}

impl AppModel {
    fn push_voice_toast(
        &mut self,
        level: ToastLevel,
        title: String,
        detail: Option<String>,
        now: Instant,
    ) {
        self.core.push_toast(level, title, detail, now);
    }

    fn fail_voice_toast(
        &mut self,
        title: String,
        detail: String,
        now: Instant,
        update: &mut AppUpdate,
    ) {
        self.push_voice_toast(ToastLevel::Error, title, Some(detail), now);
        update.voice = true;
        update.toasts = true;
        update.voice_transcript = Some(VoiceTranscriptUpdate::Cancel);
    }

    /// Starts a new voice capture and transcription stream on the daemon.
    pub fn start_voice(&mut self, trigger: VoiceTrigger, cx: &mut Context<Self>) {
        if !self.voice.is_idle() {
            return;
        }
        let Some(client) = self.client.clone() else {
            self.push_voice_toast(
                ToastLevel::Error,
                t!("shell-error-not-connected-daemon"),
                None,
                Instant::now(),
            );
            cx.emit(AppUpdate {
                toasts: true,
                ..AppUpdate::default()
            });
            cx.notify();
            return;
        };

        self.voice = VoiceState::Connecting { trigger };
        emit_voice(cx, true, None);

        let mode = match self.core.config.voice.transport {
            VoiceTransportMode::Auto => VoiceStreamMode::Auto,
            VoiceTransportMode::Streaming => VoiceStreamMode::Streaming,
            VoiceTransportMode::Batch => VoiceStreamMode::Batch,
        };
        let model = non_empty(&self.core.config.voice.model);
        let language = non_empty(&self.core.config.voice.language);
        let device = non_empty(&self.core.config.voice.device);
        let noise_suppression = self.core.config.voice.noise_suppression;
        let live_mode = self.core.config.voice.live_mode;
        let silence_timeout_ms = self.core.config.voice.silence_timeout_ms;
        let bg_tx = self.bg_tx.clone();

        self.rt_handle.spawn(async move {
            let start_reply = client
                .request(Request::VoiceStart {
                    model,
                    language,
                    prompt: None,
                    mode,
                })
                .await;
            let (stream_id, actual_mode, active_model) = match start_reply {
                Ok(Reply::VoiceStarted {
                    stream_id,
                    mode,
                    model,
                    ..
                }) => (stream_id, mode, model),
                other => {
                    send_voice_start_err(
                        &bg_tx,
                        trigger,
                        VoiceStartFailure::Start(reply_error_message(other)),
                    );
                    return;
                }
            };

            let (chunk_tx, mut chunk_rx) = mpsc::channel::<CaptureChunk>(CAPTURE_CHANNEL_CAP);
            let capture_res =
                tokio::task::spawn_blocking(move || crate::voice::start_capture(device, chunk_tx))
                    .await;
            let capture = match capture_res
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()))
            {
                Ok(handle) => handle,
                Err(msg) => {
                    let _ = client.request(Request::VoiceCancel { stream_id }).await;
                    send_voice_start_err(&bg_tx, trigger, VoiceStartFailure::Mic(msg));
                    return;
                }
            };

            let fwd_client = client.clone();
            let fwd_bg_tx = bg_tx.clone();
            let fwd_stream_id = stream_id.clone();
            let forward_task = tokio::spawn(async move {
                let mut suppressor =
                    noise_suppression.then(crate::voice::dsp::NoiseSuppressor::new);
                let mut vad = live_mode
                    .then(|| crate::voice::vad::VoiceActivityDetector::new(silence_timeout_ms));
                let mut last_progress = 0.0f32;
                while let Some(mut chunk) = chunk_rx.recv().await {
                    if let Some(ns) = &mut suppressor {
                        ns.process_pcm16_in_place(&mut chunk.pcm16);
                        chunk.level = crate::voice::audio::pcm16_rms_level(&chunk.pcm16);
                    }
                    let byte_len = chunk.pcm16.len();
                    let _ = fwd_bg_tx.send(GuiBg::Frontend(GuiBgResponse::VoiceLevel {
                        stream_id: fwd_stream_id.clone(),
                        level: chunk.level,
                        bytes: byte_len,
                    }));
                    if let Some(detector) = &mut vad {
                        let out = detector.push_pcm16(&chunk.pcm16);
                        let end = out.state == crate::voice::vad::VadState::EndOfUtterance;
                        if end
                            || (out.silence_progress - last_progress).abs() >= 0.05
                            || (out.silence_progress == 0.0 && last_progress > 0.0)
                        {
                            last_progress = out.silence_progress;
                            let _ = fwd_bg_tx.send(GuiBg::Frontend(GuiBgResponse::VoiceVad {
                                stream_id: fwd_stream_id.clone(),
                                silence_progress: out.silence_progress,
                                end_of_utterance: end,
                            }));
                        }
                    }
                    let pcm_base64 = base64::engine::general_purpose::STANDARD.encode(&chunk.pcm16);
                    match fwd_client
                        .request(Request::VoiceChunk {
                            stream_id: fwd_stream_id.clone(),
                            pcm_base64,
                        })
                        .await
                    {
                        Ok(Reply::Ok) => {}
                        other => {
                            let _ =
                                fwd_bg_tx.send(GuiBg::Frontend(GuiBgResponse::VoiceChunkFailed {
                                    stream_id: fwd_stream_id,
                                    message: reply_error_message(other),
                                }));
                            break;
                        }
                    }
                }
            });

            let _ = bg_tx.send(GuiBg::Frontend(GuiBgResponse::VoiceReady {
                trigger,
                result: Ok(VoiceReadyPayload {
                    stream_id,
                    mode: actual_mode,
                    model: active_model,
                    capture,
                    forward_task,
                }),
            }));
        });
    }

    /// Stops recording, flushes trailing audio chunks, and requests final transcription.
    pub fn finish_voice(&mut self, cx: &mut Context<Self>) {
        self.finish_voice_with(None, false, cx);
    }

    fn finish_voice_with(
        &mut self,
        auto_send_override: Option<bool>,
        resume_live: bool,
        cx: &mut Context<Self>,
    ) {
        if self.voice.is_connecting() {
            self.cancel_voice(cx);
            return;
        }
        let VoiceState::Recording {
            started_at,
            total_bytes,
            ..
        } = &self.voice
        else {
            return;
        };
        if started_at.elapsed() < MIN_RECORDING_ELAPSED && *total_bytes == 0 {
            self.cancel_voice(cx);
            self.push_voice_toast(
                ToastLevel::Info,
                t!("shell-voice-too-short"),
                None,
                Instant::now(),
            );
            cx.emit(AppUpdate {
                toasts: true,
                ..AppUpdate::default()
            });
            cx.notify();
            return;
        }

        let Some(client) = self.client.clone() else {
            let _ = self.reset_voice_local(false);
            emit_voice(cx, true, Some(VoiceTranscriptUpdate::Cancel));
            return;
        };
        let VoiceState::Recording {
            stream_id,
            model,
            capture,
            forward_task,
            ..
        } = std::mem::replace(&mut self.voice, VoiceState::Idle)
        else {
            return;
        };

        if let Some(handle) = &capture {
            handle.signal_stop();
        }
        self.voice = VoiceState::Transcribing {
            stream_id: stream_id.clone(),
            model,
            auto_send_override,
            resume_live,
        };
        emit_voice(cx, true, None);

        let bg_tx = self.bg_tx.clone();
        self.rt_handle.spawn(async move {
            if let Some(handle) = capture {
                let _ = tokio::task::spawn_blocking(move || drop(handle)).await;
            }
            if let Some(task) = forward_task {
                let _ = task.await;
            }
            let result = client
                .request_with_timeout(
                    Request::VoiceFinish {
                        stream_id: stream_id.clone(),
                    },
                    VOICE_FINISH_TIMEOUT,
                )
                .await;
            let _ = bg_tx.send(GuiBg::Frontend(GuiBgResponse::VoiceFinished {
                stream_id,
                result,
            }));
        });
    }

    /// Cancels any active voice recording or transcription and clears the draft span.
    pub fn cancel_voice(&mut self, cx: &mut Context<Self>) {
        if self.voice.is_idle() {
            return;
        }
        if let Some(stream_id) = self.reset_voice_local(false) {
            send_cancel(&self.rt_handle, self.client.clone(), stream_id);
        }
        emit_voice(cx, true, Some(VoiceTranscriptUpdate::Cancel));
    }

    /// Stops any active capture thread synchronously when shutting down the window.
    pub(crate) fn abort_voice_capture_on_shutdown(&mut self) {
        let _ = self.reset_voice_local(true);
    }

    fn reset_voice_local(&mut self, sync_stop: bool) -> Option<String> {
        match std::mem::replace(&mut self.voice, VoiceState::Idle) {
            VoiceState::Idle | VoiceState::Connecting { .. } => None,
            VoiceState::Recording {
                stream_id,
                capture,
                forward_task,
                ..
            } => {
                if let Some(task) = forward_task {
                    task.abort();
                }
                if sync_stop {
                    if let Some(mut handle) = capture {
                        handle.stop();
                    }
                } else {
                    stop_and_drop_capture(&self.rt_handle, capture);
                }
                Some(stream_id)
            }
            VoiceState::Transcribing { stream_id, .. } => Some(stream_id),
        }
    }

    pub(crate) fn fold_voice_ready(
        &mut self,
        trigger: VoiceTrigger,
        result: Result<VoiceReadyPayload, VoiceStartFailure>,
        now: Instant,
        update: &mut AppUpdate,
    ) {
        if !self.voice.is_connecting() {
            if let Ok(payload) = result {
                payload.forward_task.abort();
                stop_and_drop_capture(&self.rt_handle, Some(payload.capture));
                send_cancel(&self.rt_handle, self.client.clone(), payload.stream_id);
            }
            return;
        }
        match result {
            Ok(payload) => {
                self.voice = VoiceState::Recording {
                    stream_id: payload.stream_id,
                    mode: payload.mode,
                    model: payload.model,
                    started_at: now,
                    level: 0.0,
                    last_levels: VecDeque::with_capacity(VOICE_METER_BARS),
                    partial: String::new(),
                    total_bytes: 0,
                    live_mode: self.core.config.voice.live_mode,
                    silence_progress: 0.0,
                    trigger,
                    capture: Some(payload.capture),
                    forward_task: Some(payload.forward_task),
                };
                update.voice = true;
            }
            Err(failure) => {
                self.voice = VoiceState::Idle;
                let (title, detail) = match failure {
                    VoiceStartFailure::Start(msg) => (t!("shell-voice-start-failed"), msg),
                    VoiceStartFailure::Mic(msg) => (t!("shell-voice-mic-failed"), msg),
                };
                self.fail_voice_toast(title, detail, now, update);
            }
        }
    }

    pub(crate) fn fold_voice_level(
        &mut self,
        stream_id: String,
        level: f32,
        bytes: usize,
        update: &mut AppUpdate,
    ) {
        let VoiceState::Recording {
            stream_id: active_id,
            level: active_level,
            last_levels,
            total_bytes,
            ..
        } = &mut self.voice
        else {
            return;
        };
        if active_id != &stream_id {
            return;
        }
        *active_level = level;
        if last_levels.len() >= VOICE_METER_BARS {
            last_levels.pop_front();
        }
        last_levels.push_back(level);
        *total_bytes = total_bytes.saturating_add(bytes);
        update.voice = true;
    }

    pub(crate) fn fold_voice_vad(
        &mut self,
        stream_id: String,
        silence_progress: f32,
        end_of_utterance: bool,
        update: &mut AppUpdate,
        cx: &mut Context<Self>,
    ) {
        let should_finish = match &mut self.voice {
            VoiceState::Recording {
                stream_id: active_id,
                silence_progress: prog,
                ..
            } if active_id == &stream_id => {
                *prog = silence_progress;
                update.voice = true;
                end_of_utterance
            }
            _ => false,
        };
        if should_finish {
            self.finish_voice_with(Some(true), self.core.config.voice.live_mode, cx);
        }
    }

    pub(crate) fn fold_voice_chunk_failed(
        &mut self,
        stream_id: String,
        message: String,
        now: Instant,
        update: &mut AppUpdate,
    ) {
        if self.voice.stream_id() != Some(stream_id.as_str()) {
            return;
        }
        if let Some(id) = self.reset_voice_local(false) {
            send_cancel(&self.rt_handle, self.client.clone(), id);
        }
        self.fail_voice_toast(t!("shell-voice-error"), message, now, update);
    }

    pub(crate) fn fold_voice_finished(
        &mut self,
        stream_id: String,
        result: Result<Reply, ClientError>,
        now: Instant,
        update: &mut AppUpdate,
        cx: &mut Context<Self>,
    ) {
        if self.voice.stream_id() != Some(stream_id.as_str()) {
            return;
        }
        let (auto_send_override, resume_live) = match &self.voice {
            VoiceState::Transcribing {
                auto_send_override,
                resume_live,
                ..
            } => (*auto_send_override, *resume_live),
            _ => (None, false),
        };
        self.voice = VoiceState::Idle;
        update.voice = true;
        let auto_send = auto_send_override.unwrap_or(self.core.config.voice.auto_send);
        let mut restart_live = false;
        match result {
            Ok(Reply::VoiceFinished { text, .. }) => {
                if text.trim().is_empty() {
                    if !resume_live {
                        self.core
                            .push_toast(ToastLevel::Info, t!("shell-voice-empty"), None, now);
                        update.toasts = true;
                    }
                    update.voice_transcript = Some(VoiceTranscriptUpdate::Cancel);
                    restart_live = resume_live && self.core.config.voice.live_mode;
                } else {
                    update.voice_transcript =
                        Some(VoiceTranscriptUpdate::Final { text, auto_send });
                    restart_live = resume_live && self.core.config.voice.live_mode;
                }
            }
            other => {
                self.fail_voice_toast(
                    t!("shell-voice-error"),
                    reply_error_message(other),
                    now,
                    update,
                );
            }
        }
        if restart_live {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.voice.is_idle() && app.core.config.voice.live_mode {
                        app.start_voice(VoiceTrigger::Button, cx);
                    }
                });
            })
            .detach();
        }
    }

    pub(crate) fn observe_voice_event(&mut self, event: &Event, update: &mut AppUpdate) {
        match event {
            Event::VoiceTranscript {
                stream_id, text, ..
            } => {
                if self.voice.stream_id() != Some(stream_id.as_str()) {
                    return;
                }
                if let VoiceState::Recording { partial, .. } = &mut self.voice {
                    partial.clone_from(text);
                }
                update.voice_transcript = Some(VoiceTranscriptUpdate::Partial(text.clone()));
            }
            Event::VoiceError { stream_id, message } => {
                if self.voice.stream_id() != Some(stream_id.as_str()) {
                    return;
                }
                let _ = self.reset_voice_local(false);
                self.fail_voice_toast(
                    t!("shell-voice-error"),
                    message.clone(),
                    Instant::now(),
                    update,
                );
            }
            _ => {}
        }
    }

    pub(crate) fn reset_voice_on_disconnect(&mut self, update: &mut AppUpdate) {
        if self.voice.is_active() {
            let _ = self.reset_voice_local(false);
            update.voice = true;
            update.voice_transcript = Some(VoiceTranscriptUpdate::Cancel);
        }
    }
}
