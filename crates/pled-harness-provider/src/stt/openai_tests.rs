use super::*;

#[test]
fn dashscope_asr_payload_uses_data_uri_and_asr_options() {
    let req = SttRequest {
        model: "qwen-audio-3.0-asr-flash".to_string(),
        pcm16: vec![0u8; 32],
        sample_rate: 16_000,
        language: Some("ru".to_string()),
        prompt: Some("Pled Harness".to_string()),
    };
    let payload = build_chat_audio_payload(&req, "QUJD", true);
    assert_eq!(payload["model"], "qwen-audio-3.0-asr-flash");
    assert_eq!(payload["asr_options"]["language"], "ru");
    assert_eq!(payload["asr_options"]["enable_itn"], false);
    let msgs = payload["messages"].as_array().expect("messages");
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0]["role"], "system");
    assert_eq!(msgs[0]["content"][0]["text"], "Pled Harness");
    assert_eq!(msgs[1]["role"], "user");
    let user_parts = msgs[1]["content"].as_array().expect("user parts");
    assert_eq!(user_parts.len(), 1);
    assert_eq!(user_parts[0]["type"], "input_audio");
    assert_eq!(
        user_parts[0]["input_audio"]["data"],
        "data:audio/wav;base64,QUJD"
    );
}

#[test]
fn standard_chat_audio_payload_keeps_text_instruction_and_raw_b64() {
    let req = SttRequest {
        model: "gpt-4o-audio-preview".to_string(),
        pcm16: vec![0u8; 32],
        sample_rate: 16_000,
        language: Some("en".to_string()),
        prompt: None,
    };
    let payload = build_chat_audio_payload(&req, "QUJD", false);
    assert!(payload.get("asr_options").is_none());
    let msgs = payload["messages"].as_array().expect("messages");
    assert_eq!(msgs.len(), 1);
    let parts = msgs[0]["content"].as_array().expect("parts");
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0]["type"], "text");
    assert_eq!(parts[1]["input_audio"]["data"], "QUJD");
    assert_eq!(parts[1]["input_audio"]["format"], "wav");
}

#[test]
fn dashscope_native_asr_payload_uses_user_context_and_parameters() {
    let long_prompt = "x".repeat(500);
    let req = SttRequest {
        model: "qwen-audio-3.0-asr-flash".to_string(),
        pcm16: vec![0u8; 32],
        sample_rate: 16_000,
        language: Some("ru".to_string()),
        prompt: Some(long_prompt),
    };
    let payload = build_dashscope_asr_payload(&req, "QUJD");
    assert_eq!(payload["model"], "qwen-audio-3.0-asr-flash");
    assert_eq!(payload["parameters"]["format"], "wav");
    assert_eq!(payload["parameters"]["sample_rate"], "16000");
    assert_eq!(payload["parameters"]["language_hints"], json!(["ru"]));
    let msgs = payload["input"]["messages"].as_array().expect("messages");
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0]["role"], "user");
    assert_eq!(msgs[0]["content"][0]["type"], "input_text");
    assert_eq!(
        msgs[0]["content"][0]["text"]
            .as_str()
            .expect("clipped prompt")
            .chars()
            .count(),
        400
    );
    assert_eq!(msgs[1]["role"], "user");
    assert_eq!(
        msgs[1]["content"][0]["input_audio"]["data"],
        "data:audio/wav;base64,QUJD"
    );
}

#[test]
fn dashscope_native_asr_extracts_text_sentence_and_silence() {
    assert_eq!(
        extract_dashscope_asr_text(&json!({ "output": { "text": " привет " } })).as_deref(),
        Some("привет")
    );
    assert_eq!(
        extract_dashscope_asr_text(&json!({ "output": { "sentence": { "text": "hello" } } }))
            .as_deref(),
        Some("hello")
    );
    assert_eq!(
        extract_dashscope_asr_text(&json!({
            "output": { "sentences": [{ "text": "one" }, { "text": " two " }] }
        }))
        .as_deref(),
        Some("one two")
    );
    assert_eq!(
        extract_dashscope_asr_text(&json!({ "output": { "text": "" } })).as_deref(),
        Some("")
    );
    assert_eq!(extract_dashscope_asr_text(&json!({ "output": {} })), None);
}

#[test]
fn dashscope_asr_400_empty_json_handles_silence_and_nonsilence() {
    let silence = vec![0u8; 320];
    assert_eq!(
        handle_dashscope_asr_http_error(400, "{}", &silence, "Qwen").unwrap(),
        ""
    );
    let tone: Vec<u8> = (0..160i16).flat_map(|i| (i * 100).to_le_bytes()).collect();
    let err = handle_dashscope_asr_http_error(400, "{}", &tone, "Qwen").unwrap_err();
    assert!(
        matches!(err, ProviderError::Http { status: 400, ref message } if message.contains("no speech")),
        "unexpected error: {err:?}"
    );
    assert_eq!(
        crate::error_body::error_body_message("{}"),
        "(empty JSON error body)"
    );
}
