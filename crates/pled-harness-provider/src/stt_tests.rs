use std::collections::BTreeMap;
use std::sync::Arc;

use futures::{SinkExt, StreamExt};
use pled_harness_types::{
    ModelInfo, ModelKind, ModelRoute, ProviderConfig, ProviderDefaults, ProviderDialect,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

use super::{SttRequest, SttStreamEvent, SttStreamInput};
use crate::deepgram::DeepgramProvider;
use crate::elevenlabs::ElevenLabsProvider;
use crate::openai_compat::OpenAiCompat;
use crate::{Provider, ProviderRegistry};

async fn spawn_http_mock(
    status_line: &'static str,
    response_body: &'static str,
) -> (String, tokio::sync::oneshot::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        loop {
            let n = socket.read(&mut tmp).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let header_end = pos + 4;
                let headers = String::from_utf8_lossy(&buf[..header_end]);
                let content_len = headers
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                if buf.len() >= header_end + content_len {
                    break;
                }
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&buf).into_owned());
        let resp = format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
            response_body.len()
        );
        let _ = socket.write_all(resp.as_bytes()).await;
    });
    (format!("http://{addr}"), rx)
}

fn sample_req(model: &str) -> SttRequest {
    SttRequest {
        model: model.to_string(),
        pcm16: vec![0u8; 3200],
        sample_rate: 16_000,
        language: Some("en".to_string()),
        prompt: Some("pled".to_string()),
    }
}

#[tokio::test]
async fn openai_multipart_and_fireworks_stt_url_work() {
    let (base, rx) = spawn_http_mock("200 OK", r#"{"text":"hello whisper"}"#).await;
    let cfg = ProviderConfig {
        base_url: "https://unused.example/v1".to_string(),
        stt_url: Some(format!("{base}/v1/audio/transcriptions")),
        ..Default::default()
    };
    let provider = OpenAiCompat::new(
        "fireworks-ai",
        cfg,
        ProviderDefaults::default(),
        Some("fw_key".to_string()),
        BTreeMap::new(),
    )
    .expect("provider");
    let text = provider
        .transcribe(sample_req("whisper-v3-turbo"))
        .await
        .expect("transcribe");
    assert_eq!(text, "hello whisper");
    let raw = rx.await.expect("captured request");
    assert!(raw.starts_with("POST /v1/audio/transcriptions HTTP/1.1"));
    assert!(raw.contains("Bearer fw_key"));
    assert!(raw.contains("whisper-v3-turbo"));
    assert!(raw.contains("RIFF"));
}

#[tokio::test]
async fn openai_chat_audio_uses_input_audio_payload() {
    let (base, rx) = spawn_http_mock(
        "200 OK",
        r#"{"choices":[{"message":{"content":"hello gemini"}}]}"#,
    )
    .await;
    let cfg = ProviderConfig {
        base_url: format!("{base}/v1"),
        ..Default::default()
    };
    let provider = OpenAiCompat::new(
        "gemini",
        cfg,
        ProviderDefaults::default(),
        Some("gm_key".to_string()),
        BTreeMap::new(),
    )
    .expect("provider");
    let text = provider
        .transcribe(sample_req("gemini-2.5-flash"))
        .await
        .expect("transcribe");
    assert_eq!(text, "hello gemini");
    let raw = rx.await.expect("captured request");
    assert!(raw.starts_with("POST /v1/chat/completions HTTP/1.1"));
    assert!(raw.contains("\"input_audio\""));
    assert!(raw.contains("\"format\":\"wav\""));
}

#[tokio::test]
async fn deepgram_rest_sends_token_auth_and_wav() {
    let (base, rx) = spawn_http_mock(
        "200 OK",
        r#"{"results":{"channels":[{"alternatives":[{"transcript":"hello deepgram"}]}]}}"#,
    )
    .await;
    let cfg = ProviderConfig {
        dialect: Some(ProviderDialect::Deepgram),
        base_url: format!("{base}/v1"),
        ..Default::default()
    };
    let provider = DeepgramProvider::new(
        "deepgram",
        cfg,
        ProviderDefaults::default(),
        Some("dg_secret".to_string()),
    )
    .expect("deepgram");
    let text = provider
        .transcribe(sample_req("nova-3"))
        .await
        .expect("transcribe");
    assert_eq!(text, "hello deepgram");
    let raw = rx.await.expect("captured request");
    assert!(raw.starts_with("POST /v1/listen?model=nova-3"));
    assert!(raw.contains("Token dg_secret"));
    assert!(raw.contains("audio/wav"));
}

#[tokio::test]
async fn elevenlabs_rest_maps_realtime_model_and_xi_api_key() {
    let (base, rx) = spawn_http_mock("200 OK", r#"{"text":"hello eleven"}"#).await;
    let cfg = ProviderConfig {
        dialect: Some(ProviderDialect::ElevenLabs),
        base_url: format!("{base}/v1"),
        ..Default::default()
    };
    let provider = ElevenLabsProvider::new(
        "elevenlabs",
        cfg,
        ProviderDefaults::default(),
        Some("el_secret".to_string()),
    )
    .expect("elevenlabs");
    let text = provider
        .transcribe(sample_req("scribe_v2_realtime"))
        .await
        .expect("transcribe");
    assert_eq!(text, "hello eleven");
    let raw = rx.await.expect("captured request");
    assert!(raw.starts_with("POST /v1/speech-to-text HTTP/1.1"));
    assert!(raw.to_ascii_lowercase().contains("xi-api-key: el_secret"));
    assert!(raw.contains("scribe_v2"));
    assert!(!raw.contains("scribe_v2_realtime"));
}

#[tokio::test]
async fn openai_realtime_ws_streams_partial_and_final() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.expect("accept");
        let mut ws = tokio_tungstenite::accept_async(tcp).await.expect("ws");
        // Expect session.update, append, commit.
        let _update = ws.next().await.expect("session.update").expect("msg");
        let _append = ws.next().await.expect("append").expect("msg");
        ws.send(Message::Text(
            r#"{"type":"conversation.item.input_audio_transcription.delta","delta":"hi "}"#.into(),
        ))
        .await
        .expect("send delta");
        let _commit = ws.next().await.expect("commit").expect("msg");
        ws.send(Message::Text(
            r#"{"type":"conversation.item.input_audio_transcription.completed","transcript":"hi there"}"#
                .into(),
        ))
        .await
        .expect("send completed");
    });

    let mut session = super::openai_realtime::start_stream(
        &format!("http://{addr}/v1"),
        Some("sk_test"),
        &sample_req("gpt-4o-transcribe"),
    )
    .await
    .expect("start");
    session
        .input
        .send(SttStreamInput::Chunk(vec![0u8; 320]))
        .await
        .expect("chunk");
    assert_eq!(
        session.events.recv().await,
        Some(SttStreamEvent::Partial("hi".to_string()))
    );
    session
        .input
        .send(SttStreamInput::Finish)
        .await
        .expect("finish");
    let mut final_text = None;
    while let Some(ev) = session.events.recv().await {
        if let SttStreamEvent::Final(t) = ev {
            final_text = Some(t);
            break;
        }
    }
    assert_eq!(final_text.as_deref(), Some("hi there"));
}

#[tokio::test]
async fn deepgram_realtime_ws_streams_results_and_closes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.expect("accept");
        let mut ws = tokio_tungstenite::accept_async(tcp).await.expect("ws");
        let frame = ws.next().await.expect("audio").expect("msg");
        assert!(matches!(frame, Message::Binary(_)));
        ws.send(Message::Text(
            r#"{"type":"Results","is_final":false,"channel":{"alternatives":[{"transcript":"hel"}]}}"#
                .into(),
        ))
        .await
        .expect("interim");
        let close = ws.next().await.expect("CloseStream").expect("msg");
        assert!(close.to_text().unwrap_or("").contains("CloseStream"));
        ws.send(Message::Text(
            r#"{"type":"Results","is_final":true,"channel":{"alternatives":[{"transcript":"hello world"}]}}"#
                .into(),
        ))
        .await
        .expect("final");
        let _ = ws.close(None).await;
    });

    let mut session = super::deepgram_realtime::start_stream(
        &format!("http://{addr}/v1"),
        Some("dg_key"),
        &sample_req("nova-3"),
    )
    .await
    .expect("start");
    session
        .input
        .send(SttStreamInput::Chunk(vec![1u8; 320]))
        .await
        .expect("chunk");
    assert_eq!(
        session.events.recv().await,
        Some(SttStreamEvent::Partial("hel".to_string()))
    );
    session
        .input
        .send(SttStreamInput::Finish)
        .await
        .expect("finish");
    let mut final_text = None;
    while let Some(ev) = session.events.recv().await {
        if let SttStreamEvent::Final(t) = ev {
            final_text = Some(t);
            break;
        }
    }
    assert_eq!(final_text.as_deref(), Some("hello world"));
}

#[tokio::test]
async fn elevenlabs_realtime_ws_streams_partial_and_commit() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.expect("accept");
        let mut ws = tokio_tungstenite::accept_async(tcp).await.expect("ws");
        let chunk = ws.next().await.expect("chunk").expect("msg");
        assert!(chunk.to_text().unwrap_or("").contains("input_audio_chunk"));
        ws.send(Message::Text(
            r#"{"message_type":"partial_transcript","text":"good"}"#.into(),
        ))
        .await
        .expect("partial");
        let commit = ws.next().await.expect("commit").expect("msg");
        assert!(commit.to_text().unwrap_or("").contains("\"commit\":true"));
        ws.send(Message::Text(
            r#"{"message_type":"committed_transcript","text":"good morning"}"#.into(),
        ))
        .await
        .expect("committed");
    });

    let mut session = super::elevenlabs_realtime::start_stream(
        &format!("http://{addr}/v1"),
        Some("el_key"),
        &sample_req("scribe_v2"),
    )
    .await
    .expect("start");
    session
        .input
        .send(SttStreamInput::Chunk(vec![0u8; 320]))
        .await
        .expect("chunk");
    assert_eq!(
        session.events.recv().await,
        Some(SttStreamEvent::Partial("good".to_string()))
    );
    session
        .input
        .send(SttStreamInput::Finish)
        .await
        .expect("finish");
    let mut final_text = None;
    while let Some(ev) = session.events.recv().await {
        if let SttStreamEvent::Final(t) = ev {
            final_text = Some(t);
            break;
        }
    }
    assert_eq!(final_text.as_deref(), Some("good morning"));
}

#[tokio::test]
async fn resolve_stt_route_prefers_dedicated_stt_over_audio_chat() {
    let mut registry = ProviderRegistry::empty();
    let chat = Arc::new(crate::MockProvider::new("gemini"));
    chat.set_models(vec![ModelInfo {
        route: ModelRoute::new("gemini", "gemini-2.5-flash"),
        display_name: "Gemini 2.5 Flash".to_string(),
        kind: ModelKind::Chat,
        supports_audio: true,
        ..Default::default()
    }]);
    let stt = Arc::new(crate::MockProvider::new("deepgram"));
    stt.set_models(vec![ModelInfo {
        route: ModelRoute::new("deepgram", "nova-3"),
        display_name: "Nova 3".to_string(),
        kind: ModelKind::Stt,
        supports_audio: true,
        supports_realtime_stt: true,
        ..Default::default()
    }]);
    registry.insert(chat);
    registry.insert(stt);

    let chosen = registry
        .resolve_stt_route(None, None)
        .await
        .expect("resolved");
    assert_eq!(chosen.route, ModelRoute::new("deepgram", "nova-3"));

    let explicit = registry
        .resolve_stt_route(Some("gemini/gemini-2.5-flash"), None)
        .await
        .expect("explicit");
    assert_eq!(
        explicit.route,
        ModelRoute::new("gemini", "gemini-2.5-flash")
    );
}

#[tokio::test]
async fn alibaba_token_plan_asr_uses_dashscope_multimodal_generation_endpoint() {
    let (base, rx) = spawn_http_mock("200 OK", r#"{"output":{"text":"привет мир"}}"#).await;
    let cfg = ProviderConfig {
        base_url: format!("{base}/compatible-mode/v1"),
        ..Default::default()
    };
    let provider = OpenAiCompat::new(
        "alibaba-token-plan",
        cfg,
        ProviderDefaults::default(),
        Some("sk-sp-test".to_string()),
        BTreeMap::new(),
    )
    .expect("provider");
    let text = provider
        .transcribe(sample_req("qwen-audio-3.0-asr-flash"))
        .await
        .expect("transcribe");
    assert_eq!(text, "привет мир");
    let raw = rx.await.expect("captured request");
    assert!(
        raw.starts_with("POST /api/v1/services/aigc/multimodal-generation/generation HTTP/1.1"),
        "unexpected request line:\n{raw}"
    );
    assert!(
        raw.to_ascii_lowercase()
            .contains("x-dashscope-sse: disable"),
        "missing X-DashScope-SSE header:\n{raw}"
    );
    assert!(raw.contains("\"data:audio/wav;base64,"), "{raw}");
    assert!(raw.contains("\"language_hints\":[\"en\"]"), "{raw}");
}

#[tokio::test]
async fn resolve_stt_route_rejects_tts_model() {
    let mut registry = ProviderRegistry::empty();
    let provider = Arc::new(crate::MockProvider::new("alibaba-token-plan"));
    provider.set_models(vec![ModelInfo {
        route: ModelRoute::new("alibaba-token-plan", "qwen-audio-3.0-tts-plus"),
        display_name: "Qwen Audio 3.0 TTS Plus".to_string(),
        kind: ModelKind::Tts,
        supports_audio: false,
        ..Default::default()
    }]);
    registry.insert(provider);

    let err = registry
        .resolve_stt_route(Some("alibaba-token-plan/qwen-audio-3.0-tts-plus"), None)
        .await
        .err()
        .expect("tts route must fail");
    assert!(
        matches!(err, crate::ProviderError::Config(ref msg) if msg.contains("tts")),
        "unexpected error: {err:?}"
    );
}

#[tokio::test]
async fn resolve_stt_route_rejects_unknown_provider_prefix_upfront() {
    let mut registry = ProviderRegistry::empty();
    let provider = Arc::new(crate::MockProvider::new("alibaba-token-plan"));
    provider.set_models(vec![ModelInfo {
        route: ModelRoute::new("alibaba-token-plan", "qwen-audio-3.0-asr-flash"),
        display_name: "Qwen Audio 3.0 ASR Flash".to_string(),
        kind: ModelKind::Stt,
        supports_audio: true,
        ..Default::default()
    }]);
    registry.insert(provider);

    let err = registry
        .resolve_stt_route(Some("nonexistent/no-such-asr"), None)
        .await
        .err()
        .expect("unknown STT provider must fail upfront");
    assert!(
        matches!(err, crate::ProviderError::Config(ref msg) if msg.contains("unknown STT provider 'nonexistent'")),
        "unexpected error: {err:?}"
    );
}
