use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use pled_harness_net::HttpClient;
use pled_harness_types::media::MediaKind;
use pled_harness_types::{ModelKind, ModelRoute};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{
    BackendCtx, MediaBackend, MediaGenRequest, dashscope, download_bounded, gemini,
    generate_with_backend, media_backend_for,
};
use crate::ProviderError;

async fn mock_server<F>(handler: F) -> (String, tokio::task::JoinHandle<()>)
where
    F: Fn(String) -> (u16, &'static str, Vec<u8>) + Send + Sync + 'static,
{
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler = Arc::new(handler);
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let handler = Arc::clone(&handler);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let (status, content_type, body) = handler(req);
                let head = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), task)
}

fn test_client() -> HttpClient {
    HttpClient::from_client(reqwest::Client::new())
}

fn req_for(kind: MediaKind, model: &str, dir: &std::path::Path) -> MediaGenRequest {
    MediaGenRequest {
        kind,
        model: model.to_string(),
        prompt: "a glowing lighthouse".to_string(),
        size: Some("1024x1024".to_string()),
        aspect_ratio: Some("1:1".to_string()),
        duration_secs: (kind == MediaKind::Video).then_some(5),
        count: Some(1),
        reference_images: Vec::new(),
        output_path: None,
        output_dir: dir.to_path_buf(),
    }
}

#[test]
fn detects_backends_and_api_roots_and_builtin_models() {
    assert_eq!(
        media_backend_for(
            "alibaba-token-plan",
            "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1"
        ),
        Some(MediaBackend::DashScope)
    );
    assert_eq!(
        media_backend_for("openai-api", "https://api.openai.com/v1"),
        Some(MediaBackend::OpenAi)
    );
    assert_eq!(
        media_backend_for("xai", "https://api.x.ai/v1"),
        Some(MediaBackend::OpenAi)
    );
    assert_eq!(
        media_backend_for(
            "gemini",
            "https://generativelanguage.googleapis.com/v1beta/openai"
        ),
        Some(MediaBackend::Gemini)
    );
    assert_eq!(
        dashscope::dashscope_api_root("https://dashscope-intl.aliyuncs.com/compatible-mode/v1"),
        "https://dashscope-intl.aliyuncs.com"
    );
    assert_eq!(
        gemini::gemini_api_root("https://generativelanguage.googleapis.com/v1beta/openai"),
        "https://generativelanguage.googleapis.com/v1beta"
    );

    for id in ["alibaba-token-plan", "alibaba-token-plan-cn"] {
        let b = crate::find_builtin(id).expect("builtin");
        assert!(b.image_models.iter().any(|m| m.id == "qwen-image-3.0-pro"));
        assert!(b.image_models.iter().any(|m| m.id == "wan2.7-image"));
        assert!(b.image_models.iter().any(|m| m.id == "wan2.7-image-pro"));
        for vid in [
            "wan3.0-video",
            "happywan",
            "happyhorse-1.1-r2v",
            "happyhorse-1.1-t2v",
            "happyhorse-1.1-i2v",
        ] {
            assert!(b.video_models.iter().any(|m| m.id == vid), "{id}: {vid}");
            assert_eq!(
                crate::model_meta::kind_from_id(vid),
                ModelKind::Video,
                "{vid}"
            );
        }
    }
    assert_eq!(
        crate::model_meta::kind_from_id("wan2.7-image"),
        ModelKind::Image
    );
    assert_eq!(
        crate::model_meta::kind_from_id("qwen-image-3.0-pro"),
        ModelKind::Image
    );
    assert_eq!(
        crate::model_meta::kind_from_id("grok-imagine-image-2.0"),
        ModelKind::Image
    );
    assert_eq!(
        crate::model_meta::kind_from_id("grok-imagine-video"),
        ModelKind::Video
    );
    assert_eq!(
        crate::model_meta::kind_from_id("veo-3.1-generate-preview"),
        ModelKind::Video
    );
}

#[tokio::test]
async fn dashscope_image_async_polls_and_saves_file() {
    let base_slot = Arc::new(std::sync::OnceLock::new());
    let base_for_handler = Arc::clone(&base_slot);
    let polls = Arc::new(AtomicUsize::new(0));
    let polls_for_handler = Arc::clone(&polls);
    let (base, server) = mock_server(move |req| {
        if req.starts_with("POST /api/v1/services/aigc/image-generation/generation ") {
            assert!(req.to_ascii_lowercase().contains("x-dashscope-async: enable"));
            assert!(req.contains("\"size\":\"1024*1024\""));
            let body_str = req.split("\r\n\r\n").nth(1).unwrap_or("");
            let body_json: serde_json::Value = serde_json::from_str(body_str).unwrap();
            assert!(body_json.pointer("/input/prompt").is_none());
            assert_eq!(body_json.pointer("/input/messages/0/role"), Some(&serde_json::json!("user")));
            assert_eq!(
                body_json.pointer("/input/messages/0/content/0/text"),
                Some(&serde_json::json!("a glowing lighthouse"))
            );
            let body = r#"{"output":{"task_id":"task-1","task_status":"PENDING"}}"#;
            (200, "application/json", body.as_bytes().to_vec())
        } else if req.starts_with("GET /api/v1/tasks/task-1 ") {
            let n = polls_for_handler.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                (
                    200,
                    "application/json",
                    br#"{"output":{"task_status":"RUNNING"}}"#.to_vec(),
                )
            } else {
                let b = base_for_handler.get().unwrap();
                let body = format!(
                    r#"{{"output":{{"task_status":"SUCCEEDED","choices":[{{"message":{{"content":[{{"image":"{b}/assets/out.png"}}]}}}}]}}}}"#
                );
                (200, "application/json", body.into_bytes())
            }
        } else if req.starts_with("GET /assets/out.png ") {
            (200, "image/png", b"PNGDATA".to_vec())
        } else {
            (404, "text/plain", b"not found".to_vec())
        }
    })
    .await;
    let _ = base_slot.set(base.clone());

    let dir = tempfile::tempdir().unwrap();
    let client = test_client();
    let ctx = BackendCtx {
        provider_id: "alibaba-token-plan",
        provider_label: "Qwen Token Plan",
        base_url: &format!("{base}/compatible-mode/v1"),
        api_key: Some("sk-test"),
        headers: &[],
        client: &client,
        poll_interval: Duration::from_millis(5),
        max_polls: 5,
    };
    let res = generate_with_backend(
        MediaBackend::DashScope,
        &ctx,
        &req_for(MediaKind::Image, "qwen-image-3.0-pro", dir.path()),
    )
    .await
    .expect("dashscope image");
    server.abort();
    assert_eq!(
        res.route,
        ModelRoute::new("alibaba-token-plan", "qwen-image-3.0-pro")
    );
    assert_eq!(res.width, Some(1024));
    assert_eq!(res.height, Some(1024));
    assert_eq!(res.paths.len(), 1);
    assert_eq!(std::fs::read(&res.paths[0]).unwrap(), b"PNGDATA");
}

#[tokio::test]
async fn dashscope_legacy_text2image_uses_prompt_payload_and_path() {
    let base_slot = Arc::new(std::sync::OnceLock::new());
    let base_for_handler = Arc::clone(&base_slot);
    let (base, server) = mock_server(move |req| {
        if req.starts_with("POST /api/v1/services/aigc/text2image/image-synthesis ") {
            let body_str = req.split("\r\n\r\n").nth(1).unwrap_or("");
            let body_json: serde_json::Value = serde_json::from_str(body_str).unwrap();
            assert_eq!(
                body_json.pointer("/input/prompt"),
                Some(&serde_json::json!("a glowing lighthouse"))
            );
            assert!(body_json.pointer("/input/messages").is_none());
            let b = base_for_handler.get().unwrap();
            let body = format!(r#"{{"output":{{"results":[{{"url":"{b}/assets/legacy.png"}}]}}}}"#);
            (200, "application/json", body.into_bytes())
        } else if req.starts_with("GET /assets/legacy.png ") {
            (200, "image/png", b"LEGACY".to_vec())
        } else {
            (404, "text/plain", b"not found".to_vec())
        }
    })
    .await;
    let _ = base_slot.set(base.clone());

    let dir = tempfile::tempdir().unwrap();
    let client = test_client();
    let ctx = BackendCtx {
        provider_id: "alibaba",
        provider_label: "DashScope",
        base_url: &base,
        api_key: Some("sk-test"),
        headers: &[],
        client: &client,
        poll_interval: Duration::from_millis(5),
        max_polls: 3,
    };
    let res = generate_with_backend(
        MediaBackend::DashScope,
        &ctx,
        &req_for(MediaKind::Image, "wanx-v1", dir.path()),
    )
    .await
    .expect("legacy dashscope image");
    server.abort();
    assert_eq!(std::fs::read(&res.paths[0]).unwrap(), b"LEGACY");
}

#[tokio::test]
async fn dashscope_video_reports_failed_task() {
    let (base, server) = mock_server(move |req| {
        if req.starts_with("POST /api/v1/services/aigc/video-generation/video-synthesis ") {
            (
                200,
                "application/json",
                br#"{"output":{"task_id":"vid-fail","task_status":"PENDING"}}"#.to_vec(),
            )
        } else {
            (
                200,
                "application/json",
                br#"{"output":{"task_status":"FAILED","message":"bad prompt"}}"#.to_vec(),
            )
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let client = test_client();
    let ctx = BackendCtx {
        provider_id: "alibaba-token-plan",
        provider_label: "Qwen",
        base_url: &base,
        api_key: Some("sk-test"),
        headers: &[],
        client: &client,
        poll_interval: Duration::from_millis(5),
        max_polls: 3,
    };
    let err = generate_with_backend(
        MediaBackend::DashScope,
        &ctx,
        &req_for(MediaKind::Video, "wan3.0-video", dir.path()),
    )
    .await
    .expect_err("must fail");
    server.abort();
    assert!(matches!(err, ProviderError::Rejected(msg) if msg.contains("bad prompt")));
}

#[tokio::test]
async fn openai_image_b64_and_video_poll_work() {
    let b64 = base64::engine::general_purpose::STANDARD.encode(b"IMG");
    let base_slot = Arc::new(std::sync::OnceLock::new());
    let base_for_handler = Arc::clone(&base_slot);
    let (base, server) = mock_server(move |req| {
        if req.starts_with("POST /v1/images/generations ") {
            let body = format!(
                r#"{{"data":[{{"b64_json":"{b64}","revised_prompt":"bright lighthouse"}}]}}"#
            );
            (200, "application/json", body.into_bytes())
        } else if req.starts_with("POST /v1/videos/generations ") {
            (
                200,
                "application/json",
                br#"{"id":"job-1","status":"queued"}"#.to_vec(),
            )
        } else if req.starts_with("GET /v1/videos/generations/job-1 ") {
            let b = base_for_handler.get().unwrap();
            let body = format!(r#"{{"status":"completed","data":[{{"url":"{b}/clip.mp4"}}]}}"#);
            (200, "application/json", body.into_bytes())
        } else if req.starts_with("GET /clip.mp4 ") {
            (200, "video/mp4", b"MP4BYTES".to_vec())
        } else {
            (404, "text/plain", b"nope".to_vec())
        }
    })
    .await;
    let _ = base_slot.set(base.clone());

    let dir = tempfile::tempdir().unwrap();
    let client = test_client();
    let ctx = BackendCtx {
        provider_id: "openai-api",
        provider_label: "OpenAI",
        base_url: &format!("{base}/v1"),
        api_key: Some("sk-oai"),
        headers: &[],
        client: &client,
        poll_interval: Duration::from_millis(5),
        max_polls: 3,
    };
    let img = generate_with_backend(
        MediaBackend::OpenAi,
        &ctx,
        &req_for(MediaKind::Image, "gpt-image-2", dir.path()),
    )
    .await
    .expect("openai image");
    assert_eq!(img.revised_prompt.as_deref(), Some("bright lighthouse"));
    assert_eq!(std::fs::read(&img.paths[0]).unwrap(), b"IMG");

    let vid = generate_with_backend(
        MediaBackend::OpenAi,
        &ctx,
        &req_for(MediaKind::Video, "sora-2", dir.path()),
    )
    .await
    .expect("openai video");
    server.abort();
    assert_eq!(vid.video_duration_secs, Some(5));
    assert_eq!(std::fs::read(&vid.paths[0]).unwrap(), b"MP4BYTES");
}

#[tokio::test]
async fn gemini_imagen_flash_and_veo_work() {
    let img_b64 = base64::engine::general_purpose::STANDARD.encode(b"GEMIMG");
    let vid_b64 = base64::engine::general_purpose::STANDARD.encode(b"VEOMP4");
    let img_b64_2 = img_b64.clone();
    let (base, server) = mock_server(move |req| {
        if req.starts_with("POST /v1beta/models/imagen-4.0-generate-001:predict ") {
            let body = format!(
                r#"{{"predictions":[{{"bytesBase64Encoded":"{img_b64}","mimeType":"image/png"}}]}}"#
            );
            (200, "application/json", body.into_bytes())
        } else if req.starts_with("POST /v1beta/models/gemini-2.5-flash-image:generateContent ") {
            let body = format!(
                r#"{{"candidates":[{{"content":{{"parts":[{{"text":"caption"}},{{"inlineData":{{"mimeType":"image/jpeg","data":"{img_b64_2}"}}}}]}}}}]}}"#
            );
            (200, "application/json", body.into_bytes())
        } else if req.starts_with("POST /v1beta/models/veo-3.1-generate-preview:predictLongRunning ")
        {
            (
                200,
                "application/json",
                br#"{"name":"operations/op-9","done":false}"#.to_vec(),
            )
        } else if req.starts_with("GET /v1beta/operations/op-9 ") {
            let body = format!(
                r#"{{"name":"operations/op-9","done":true,"response":{{"predictions":[{{"video":{{"bytesBase64Encoded":"{vid_b64}","mimeType":"video/mp4"}}}}]}}}}"#
            );
            (200, "application/json", body.into_bytes())
        } else {
            (404, "text/plain", b"miss".to_vec())
        }
    })
    .await;

    let dir = tempfile::tempdir().unwrap();
    let client = test_client();
    let ctx = BackendCtx {
        provider_id: "gemini",
        provider_label: "Gemini",
        base_url: &format!("{base}/v1beta/openai"),
        api_key: Some("gm-key"),
        headers: &[],
        client: &client,
        poll_interval: Duration::from_millis(5),
        max_polls: 3,
    };

    let imagen = generate_with_backend(
        MediaBackend::Gemini,
        &ctx,
        &req_for(MediaKind::Image, "imagen-4.0-generate-001", dir.path()),
    )
    .await
    .expect("imagen");
    assert_eq!(std::fs::read(&imagen.paths[0]).unwrap(), b"GEMIMG");

    let flash = generate_with_backend(
        MediaBackend::Gemini,
        &ctx,
        &req_for(MediaKind::Image, "gemini-2.5-flash-image", dir.path()),
    )
    .await
    .expect("gemini flash image");
    assert_eq!(flash.revised_prompt.as_deref(), Some("caption"));
    assert!(flash.paths[0].ends_with(".jpg"));

    let veo = generate_with_backend(
        MediaBackend::Gemini,
        &ctx,
        &req_for(MediaKind::Video, "veo-3.1-generate-preview", dir.path()),
    )
    .await
    .expect("veo");
    server.abort();
    assert_eq!(std::fs::read(&veo.paths[0]).unwrap(), b"VEOMP4");
}

#[tokio::test]
async fn bounded_download_rejects_oversized_body() {
    let (base, server) = mock_server(|_| (200, "image/png", vec![0u8; 64])).await;
    let client = test_client();
    let err = download_bounded(&client, &format!("{base}/big.png"), &[], 16, "test", "p")
        .await
        .expect_err("must reject");
    server.abort();
    assert!(matches!(err, ProviderError::Malformed(msg) if msg.contains("limit")));
}
