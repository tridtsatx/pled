//! The same built-ins cross four different tool declaration formats.

use pled_harness_provider::{CompletionRequest, OpenAiCompat, anthropic::Anthropic, codex, devin};
use pled_harness_tools::{Tool, builtin::edit::EditTool, builtin::read::ReadTool};
use pled_harness_types::ProviderConfig;
use serde_json::{Value, json};

#[test]
fn read_and_edit_keep_both_forms_on_each_wire() {
    let cfg = ProviderConfig {
        base_url: "https://example.test/v1".into(),
        ..Default::default()
    };
    let req = CompletionRequest {
        model: "gpt-6.2-sol".into(),
        tools: vec![ReadTool.definition(), EditTool.definition()],
        ..Default::default()
    };
    let responses = codex::Codex::new(
        "openai",
        cfg.clone(),
        Default::default(),
        Some(codex::CodexAuth::oauth("test")),
        Default::default(),
    )
    .unwrap()
    .build_body(&req);
    let chat = OpenAiCompat::new(
        "chat",
        cfg.clone(),
        Default::default(),
        None,
        Default::default(),
    )
    .unwrap()
    .build_body(&req);
    let anthropic = Anthropic::new(
        "anthropic",
        cfg,
        Default::default(),
        None,
        Default::default(),
    )
    .unwrap()
    .build_body(&req);

    for (i, tool) in req.tools.iter().enumerate() {
        let schema = &tool.input_schema;
        assert_eq!(responses["tools"][i]["strict"], false);
        assert_eq!(responses["tools"][i]["parameters"], *schema);
        assert_eq!(chat["tools"][i]["function"]["parameters"], *schema);
        assert_eq!(anthropic["tools"][i]["input_schema"], *schema);
        let encoded = devin::encode_tool(tool);
        let (_, _, field) = devin::Reader::new(encoded.as_bytes())
            .map(Result::unwrap)
            .find(|(n, _, _)| *n == 3)
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(field.as_str().unwrap()).unwrap(),
            *schema
        );
    }

    let read = &req.tools[0].input_schema;
    assert_eq!(read["required"], json!(["path"]));
    assert_eq!(read["properties"]["offset"]["type"], "integer");
    assert_eq!(read["properties"]["expand"]["items"]["type"], "string");
    let edit = &req.tools[1].input_schema["properties"];
    assert_eq!(edit["ops"]["items"]["required"], json!(["op"]));
    assert_eq!(edit["old_string"]["type"], "string");
}
