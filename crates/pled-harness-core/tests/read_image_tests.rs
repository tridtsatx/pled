use base64::{Engine as _, engine::general_purpose::STANDARD};
use pled_harness_image::store;
use pled_harness_provider::{CompletionRequest, Provider, anthropic::Anthropic, codex::Codex};
use pled_harness_tools::{Tool, builtin::read::ReadTool, test_support::stub_ctx};
use pled_harness_types::{Message, ProviderConfig};
use serde_json::json;

#[tokio::test]
async fn stored_read_png_reaches_vision_models() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(store::init(tmp.path().join("images")));
    let mut ctx = stub_ctx(Default::default());
    ctx.cwd = tmp.path().into();
    image::RgbaImage::new(4, 2)
        .save(ctx.cwd.join("schematic.png"))
        .unwrap();
    let out = ReadTool
        .call(json!({"path":"schematic.png"}), &ctx)
        .await
        .unwrap();
    assert!(!out.is_error, "{}", out.content);
    let png = STANDARD.encode(store::load(&out.images[0].hash).unwrap());
    let result = Message::tool_result_with_images(ctx.call_id, out.content, false, &out.images);
    let mut req = CompletionRequest {
        model: "gpt-6.2-sol".into(),
        messages: vec![result.into()],
        ..Default::default()
    };
    let cfg = ProviderConfig {
        base_url: "https://example.invalid".into(),
        ..Default::default()
    };
    let codex = Codex::new(
        "openai",
        cfg.clone(),
        Default::default(),
        None,
        Default::default(),
    )
    .unwrap();
    assert!(codex.model_info(&req.model).supports_vision);
    let input = &codex.build_body(&req)["input"];
    assert_eq!(input[1]["content"][1]["type"], "input_image");
    assert_eq!(
        input[1]["content"][1]["image_url"],
        format!("data:image/png;base64,{png}")
    );

    req.model = "claude-3-opus".into();
    let claude = Anthropic::new(
        "anthropic",
        cfg,
        Default::default(),
        None,
        Default::default(),
    )
    .unwrap();
    assert!(claude.model_info(&req.model).supports_vision);
    let result = &claude.build_body(&req)["messages"][0]["content"][0];
    assert_eq!(result["content"][1]["source"]["data"], png);
}
