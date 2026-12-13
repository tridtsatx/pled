use std::collections::BTreeMap;
use std::sync::Arc;

use pled_harness_types::{
    CallId, ContentBlock, Effort, Message, MessageKind, ModelRoute, ProviderConfig,
    ProviderDefaults, Role, ToolDefinition,
};
use serde_json::json;

use super::*;
use crate::{CompletionRequest, OpenAiCompat, Provider};

fn provider(base_url: &str) -> OpenAiCompat {
    let cfg = ProviderConfig {
        base_url: base_url.to_string(),
        ..ProviderConfig::default()
    };
    OpenAiCompat::new("p", cfg, ProviderDefaults::default(), None, BTreeMap::new())
        .expect("provider builds")
}

fn request(model: &str) -> CompletionRequest {
    CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: model.to_string(),
        system_static: "sys".to_string(),
        system_dynamic: String::new(),
        messages: vec![std::sync::Arc::new(Message::user("hi"))],
        tools: vec![],
        effort: Some(Effort::Medium),
        max_output_tokens: Some(1000),
        cache_key: None,
        wait_observer: Default::default(),
    }
}

fn tool_turn(id: &str) -> Vec<Message> {
    vec![
        Message::new(
            Role::Assistant,
            vec![ContentBlock::ToolUse {
                id: CallId::new(id),
                name: "ls".to_string(),
                input: json!({}),
            }],
        ),
        Message::tool_result(CallId::new(id), "ok", false),
    ]
}

#[test]
fn host_of_strips_scheme_port_path_and_credentials() {
    assert_eq!(host_of("https://API.Z.ai/api/paas/v4"), "api.z.ai");
    assert_eq!(host_of("http://localhost:11434/v1"), "localhost");
    assert_eq!(
        host_of("https://user:pw@example.test:8443/x?y#z"),
        "example.test"
    );
    assert_eq!(host_of("example.test/v1"), "example.test");
}

#[test]
fn for_base_url_matches_builtin_hosts_and_defaults_otherwise() {
    let kimi = Compat::for_base_url("https://api.kimi.com/coding/v1");
    assert_eq!(kimi.default_max_tokens, Some(32_768));
    let moonshot_cn = Compat::for_base_url("https://api.moonshot.cn/v1");
    assert_eq!(moonshot_cn.default_max_tokens, Some(32_768));
    let openai = Compat::for_base_url("https://api.openai.com/v1");
    assert_eq!(openai.max_tokens_field, MaxTokensField::MaxCompletionTokens);
    let local = Compat::for_base_url("http://localhost:1234/v1");
    assert_eq!(local.max_tokens_field, MaxTokensField::MaxTokens);
    assert_eq!(local.default_max_tokens, None);
}

#[test]
fn tool_id_sanitizes_charset_and_keeps_tail_within_limit() {
    let openai = Compat::for_base_url("https://api.openai.com/v1");
    assert_eq!(openai.tool_id("call_1"), "call_1");
    assert_eq!(openai.tool_id("call|fc.1"), "call_fc_1");
    let long = format!("{}-tail", "x".repeat(60));
    let out = openai.tool_id(&long);
    assert_eq!(out.chars().count(), 40);
    assert!(out.ends_with("-tail"));
    assert_eq!(Compat::DEFAULT.tool_id("a|b"), "a|b");
}

#[test]
fn gemini_strips_schema_keywords_and_model_prefix() {
    let gemini = Compat::for_base_url("https://generativelanguage.googleapis.com/v1beta/openai");
    let schema = json!({
        "$schema": "http://json-schema.org/draft-07/schema#",
        "type": "object",
        "additionalProperties": false,
        "properties": { "a": { "type": "object", "additionalProperties": false } }
    });
    let cleaned = gemini.clean_schema(&schema);
    assert!(cleaned.get("$schema").is_none());
    assert!(cleaned.get("additionalProperties").is_none());
    assert!(
        cleaned["properties"]["a"]
            .get("additionalProperties")
            .is_none()
    );
    assert_eq!(cleaned["type"], "object");
    assert_eq!(gemini.model_id("models/gemini-2.5-pro"), "gemini-2.5-pro");
    assert_eq!(gemini.model_id("gemini-2.5-pro"), "gemini-2.5-pro");
    assert!(gemini.heuristic_reasoning("gemini-2.5-flash"));
    assert!(!gemini.heuristic_reasoning("gemini-2.0-flash"));
}

#[test]
fn openai_uses_max_completion_tokens() {
    let body = provider("https://api.openai.com/v1").build_body(&request("gpt-5.5"));
    assert_eq!(body["max_completion_tokens"], 1000);
    assert!(body.get("max_tokens").is_none());
    assert_eq!(body["reasoning_effort"], "medium");
}

#[test]
fn openrouter_nests_reasoning_effort() {
    let body = provider("https://openrouter.ai/api/v1").build_body(&request("openai/gpt-5.5"));
    assert_eq!(body["reasoning"]["effort"], "medium");
    assert!(body.get("reasoning_effort").is_none());
    assert_eq!(body["max_tokens"], 1000);
}

#[test]
fn zai_toggles_thinking() {
    let p = provider("https://api.z.ai/api/coding/paas/v4");
    let body = p.build_body(&request("glm-5.3"));
    assert_eq!(body["thinking"]["type"], "enabled");
    assert!(body.get("reasoning_effort").is_none());
    let plain = p.build_body(&request("glm-4-plus"));
    assert!(plain.get("thinking").is_none());
}

#[test]
fn kimi_k3_uses_tiered_effort_and_k2_toggles() {
    let p = provider("https://api.moonshot.ai/v1");
    let k3 = p.build_body(&request("kimi-k3"));
    assert_eq!(k3["reasoning_effort"], "high");
    let mut max_req = request("kimi-k3");
    max_req.effort = Some(Effort::Max);
    assert_eq!(p.build_body(&max_req)["reasoning_effort"], "max");
    let k2 = p.build_body(&request("kimi-k2.7-code"));
    assert_eq!(k2["thinking"]["type"], "enabled");
}

#[test]
fn kimi_always_sends_max_tokens_and_pads_tool_turns() {
    let p = provider("https://api.kimi.com/coding/v1");
    let mut req = request("kimi-for-coding");
    req.max_output_tokens = None;
    req.messages
        .extend(tool_turn("call_1").into_iter().map(std::sync::Arc::new));
    let body = p.build_body(&req);
    assert_eq!(body["max_tokens"], 32_768);
    let assistant = &body["messages"][2];
    assert_eq!(assistant["content"], ".");
    assert_eq!(assistant["reasoning_content"], ".");
}

#[test]
fn default_endpoint_keeps_plain_openai_shape() {
    let p = provider("http://localhost:11434/v1");
    let mut req = request("llama3");
    req.messages
        .extend(tool_turn("call|1").into_iter().map(std::sync::Arc::new));
    let body = p.build_body(&req);
    assert_eq!(body["max_tokens"], 1000);
    let assistant = &body["messages"][2];
    assert!(assistant["content"].is_null());
    assert!(assistant.get("reasoning_content").is_none());
    assert_eq!(assistant["tool_calls"][0]["id"], "call|1");
}

#[test]
fn tool_ids_stay_paired_after_sanitizing() {
    let p = provider("https://openrouter.ai/api/v1");
    let mut req = request("openai/gpt-5.5");
    req.messages.extend(
        tool_turn("call|odd.id")
            .into_iter()
            .map(std::sync::Arc::new),
    );
    req.tools = vec![ToolDefinition {
        name: "ls".to_string(),
        description: "d".to_string(),
        input_schema: json!({"type": "object"}),
    }];
    let body = p.build_body(&req);
    let msgs = body["messages"].as_array().expect("messages");
    assert_eq!(msgs[2]["tool_calls"][0]["id"], "call_odd_id");
    assert_eq!(msgs[3]["tool_call_id"], "call_odd_id");
}

#[test]
fn effort_str_tables() {
    for wire in [
        ReasoningWire::ReasoningEffort,
        ReasoningWire::ReasoningObject,
    ] {
        let sent: Vec<&str> = Effort::ALL
            .into_iter()
            .map(|e| Compat::effort_str(wire, e))
            .collect();
        assert_eq!(sent, ["low", "medium", "high", "xhigh", "max"], "{wire:?}");
    }
    let tiered: Vec<&str> = Effort::ALL
        .into_iter()
        .map(|e| Compat::effort_str(ReasoningWire::ReasoningEffortTiered, e))
        .collect();
    assert_eq!(tiered, ["low", "high", "high", "max", "max"]);
    assert_eq!(
        Compat::effort_str(ReasoningWire::ThinkingToggle, Effort::XHigh),
        "xhigh"
    );
    assert_eq!(
        Compat::effort_str(ReasoningWire::Unsupported, Effort::Max),
        "max"
    );
    assert_eq!(
        Compat::effort_str(ReasoningWire::ReasoningEffortTiered, Effort::Medium),
        "high"
    );
    assert_eq!(
        Compat::effort_str(ReasoningWire::ReasoningEffortTiered, Effort::Low),
        "low"
    );
}

fn body_at(base_url: &str, model: &str, effort: Effort) -> serde_json::Value {
    let mut req = request(model);
    req.effort = Some(effort);
    provider(base_url).build_body(&req)
}

const TOKEN_PLAN: &str = "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1";

/// The Qwen Token Plan validates `reasoning_effort` per model (verified live on
/// 2026-12-09): the ladder is the family's, and a family nobody documented is
/// unrestricted until the gateway's own 400 names its values.
#[test]
fn qwen_token_plan_ladders_belong_to_the_model_family() {
    for base in [
        TOKEN_PLAN,
        "https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1",
        "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
    ] {
        let compat = Compat::for_base_url(base);
        assert_eq!(
            compat.model_ladder("glm-5.4"),
            Some(vec![Effort::Low, Effort::High, Effort::Max]),
            "{base}"
        );
        assert_eq!(
            compat.model_ladder("qwen3.8-max"),
            Some(vec![Effort::Low, Effort::Medium, Effort::XHigh]),
            "{base}"
        );
        assert_eq!(
            compat.model_ladder("qwen4-max"),
            Some(vec![Effort::Low, Effort::High, Effort::XHigh]),
            "{base}"
        );
        for unknown in ["qwen3.7-plus", "kimi-k2.7-code", "deepseek-v4-pro"] {
            assert_eq!(compat.model_ladder(unknown), None, "{unknown}");
        }
    }
    // No gateway-wide folding any more: the level goes out as chosen.
    assert_eq!(
        body_at(TOKEN_PLAN, "qwen3.8-max", Effort::XHigh)["reasoning_effort"],
        "xhigh"
    );
    assert_eq!(
        body_at(TOKEN_PLAN, "qwen3.7-plus", Effort::Medium)["reasoning_effort"],
        "medium"
    );
}

#[test]
fn dashscope_and_coding_plan_send_the_plain_effort_to_reasoning_qwen_only() {
    for base in [
        "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        "https://coding-intl.dashscope.aliyuncs.com/v1",
    ] {
        assert_eq!(
            body_at(base, "qwen3.7-plus", Effort::Medium)["reasoning_effort"],
            "medium"
        );
        assert!(
            body_at(base, "qwen-max", Effort::Medium)
                .get("reasoning_effort")
                .is_none()
        );
    }
}

const GO: &str = "https://opencode.ai/zen/go/v1";
const FLASH: &str = "deepseek-v4.1-flash";

fn tool_request(model: &str) -> CompletionRequest {
    let mut req = request(model);
    req.tools.push(ToolDefinition {
        name: "ls".into(),
        description: "list".into(),
        input_schema: json!({"type": "object"}),
    });
    req
}

fn step(req: &mut CompletionRequest, id: &str, reasoning: &str) {
    let mut messages = tool_turn(id);
    messages[0].meta.reasoning_route = Some(Box::new(ModelRoute::new("p", &req.model)));
    messages[0].content.insert(
        0,
        ContentBlock::Reasoning {
            text: reasoning.into(),
            signature: None,
        },
    );
    req.messages.extend(crate::shared(messages));
}

#[test]
fn deepseek_go_replays_the_tool_loop_from_first_use_with_a_stable_prefix() {
    let p = provider(GO);
    let mut req = tool_request(FLASH);
    let first = p.build_body(&req);
    step(&mut req, "a", " inspect\n");
    let second = p.build_body(&req);
    assert_eq!(second["messages"][2]["reasoning_content"], " inspect\n");
    assert!(second["messages"][2]["content"].is_null());
    req.messages.push(Arc::new(
        Message::user("state").with_kind(MessageKind::SystemReminder),
    ));
    step(&mut req, "b", "check");
    req.messages.push(Arc::new(
        Message::user("agent finished").with_kind(MessageKind::Injected),
    ));
    let third = p.build_body(&req);
    assert_eq!(third["messages"][2]["reasoning_content"], " inspect\n");
    assert_eq!(third["messages"][5]["reasoning_content"], "check");

    req.messages.push(Arc::new(Message::assistant_text("done")));
    req.messages.push(Arc::new(Message::user("next")));
    let next = p.build_body(&req);
    assert_eq!(next["messages"][2]["reasoning_content"], " inspect\n");
    assert_eq!(next["messages"][5]["reasoning_content"], "check");
    assert_eq!(next["messages"][8]["reasoning_content"], ".");
    for (before, after) in [(&first, &second), (&second, &third), (&third, &next)] {
        let prefix = before["messages"].as_array().unwrap();
        assert_eq!(
            serde_json::to_vec(prefix).unwrap(),
            serde_json::to_vec(&after["messages"].as_array().unwrap()[..prefix.len()]).unwrap()
        );
    }

    req.tools.clear();
    assert!(!p.build_body(&req).to_string().contains("reasoning_content"));
}

#[test]
fn deepseek_replays_even_non_tool_answers_only_when_sending_tools() {
    let router = "https://openrouter.ai/api/v1";
    for (base, model, key) in [
        ("https://api.deepseek.com", FLASH, "reasoning_content"),
        (GO, FLASH, "reasoning_content"),
        (TOKEN_PLAN, FLASH, "reasoning_content"),
        (router, "deepseek/deepseek-v4-pro", "reasoning"),
        ("https://gateway.test", "DeepSeek-V3.2", "reasoning_content"),
    ] {
        let p = provider(base);
        let mut req = tool_request(model);
        step(&mut req, "a", "inspect");
        let mut answer = Message::assistant_text("done");
        answer.meta.reasoning_route = Some(Box::new(ModelRoute::new("p", model)));
        answer.content.push(ContentBlock::Reasoning {
            text: "conclude".into(),
            signature: None,
        });
        req.messages.push(Arc::new(answer));
        req.messages.push(Arc::new(Message::user("next")));
        step(&mut req, "b", "second turn");
        let body = p.build_body(&req);
        assert_eq!(body["messages"][2][key], "inspect", "{base}");
        assert_eq!(body["messages"][4][key], "conclude", "{base}");
        assert_eq!(body["messages"][6][key], "second turn", "{base}");

        req.tools.clear();
        let body = p.build_body(&req);
        for msg in body["messages"].as_array().unwrap() {
            assert!(msg.get("reasoning_content").is_none(), "{base}: {msg}");
            assert!(msg.get("reasoning").is_none(), "{base}: {msg}");
        }
    }
}

#[test]
fn deepseek_uses_the_effective_tool_list_after_filtering_and_overrides() {
    let mut req = tool_request(FLASH);
    step(&mut req, "a", "inspect");
    for (tools_allowed, extra, replay) in [
        (false, None, false),
        (true, Some(json!({"tools": []})), false),
        (true, Some(json!({"tools": null})), false),
        (false, Some(json!({"tools": [{"type":"web_search"}]})), true),
    ] {
        let cfg = ProviderConfig {
            base_url: GO.into(),
            models: vec![pled_harness_types::ModelConfig {
                id: FLASH.into(),
                supports_tools: Some(tools_allowed),
                ..Default::default()
            }],
            extra_body: extra,
            ..Default::default()
        };
        let p = OpenAiCompat::new("p", cfg, Default::default(), None, BTreeMap::new()).unwrap();
        let body = p.build_body(&req);
        assert_eq!(
            body["messages"][2].get("reasoning_content"),
            replay.then(|| json!("inspect")).as_ref()
        );
    }
}

#[test]
fn reasoning_never_crosses_provider_or_model_or_replays_unattributed_history() {
    let p = provider(GO);
    let mut req = tool_request(FLASH);
    for origin in [
        None,
        Some(ModelRoute::new("elsewhere", FLASH)),
        Some(ModelRoute::new("p", "deepseek-v4-pro")),
    ] {
        step(&mut req, "a", "private");
        Arc::make_mut(&mut req.messages[1]).meta.reasoning_route = origin.map(Box::new);
        let body = p.build_body(&req);
        assert_eq!(body["messages"][2]["reasoning_content"], ".");
        assert!(!body.to_string().contains("private"));
        req.messages.truncate(1);
    }
}

#[test]
fn signed_thinking_is_not_plaintext_replay_even_with_matching_metadata() {
    let mut req = tool_request(FLASH);
    step(&mut req, "a", "secret");
    let msg = Arc::make_mut(&mut req.messages[1]);
    let ContentBlock::Reasoning { signature, .. } = &mut msg.content[0] else {
        unreachable!()
    };
    *signature = Some("signature".into());
    let body = provider(GO).build_body(&req);
    assert_eq!(body["messages"][2]["reasoning_content"], ".");
    assert!(!body.to_string().contains("secret"));
    assert!(!body.to_string().contains("signature"));
}

#[test]
fn reasoning_is_replayed_whole_or_not_at_all_at_the_per_message_limit() {
    let prefix = "x".repeat(128 * 1024 - 3);
    for (base, model, fallback) in [
        (GO, FLASH, Some(".")),
        ("https://api.deepseek.com", FLASH, Some(".")),
        ("https://api.moonshot.ai/v1", "kimi-k3", Some(".")),
        (TOKEN_PLAN, "qwen4-max", None),
        (GO, "glm-5.3", None),
    ] {
        let p = provider(base);
        let mut req = tool_request(model);
        for (id, suffix) in [("a", "界"), ("b", "y界")] {
            step(&mut req, id, &prefix);
            let index = req.messages.len() - 2;
            Arc::make_mut(&mut req.messages[index])
                .content
                .push(ContentBlock::Reasoning {
                    text: suffix.into(),
                    signature: None,
                });
        }
        let before = p.build_body(&req);
        assert_eq!(
            before["messages"][2]["reasoning_content"],
            format!("{prefix}界")
        );
        assert_eq!(
            before["messages"][4].get("reasoning_content"),
            fallback.map(serde_json::Value::from).as_ref(),
            "{model}"
        );
        step(&mut req, "c", "next");
        let after = p.build_body(&req);
        assert_eq!(after["messages"][2], before["messages"][2]);
        assert_eq!(after["messages"][4], before["messages"][4]);
        assert_eq!(after["messages"][6]["reasoning_content"], "next");
    }
}

#[test]
fn replay_uses_the_endpoints_field_and_history_policy_without_padding_optional_fields() {
    let content = "reasoning_content";
    let zai = "https://api.z.ai/api/paas/v4";
    let coding = "https://open.bigmodel.cn/api/coding/paas/v4";
    let router = "https://openrouter.ai/api/v1";
    let tokenhub = "https://tokenhub.tencentmaas.com/plan/v3";
    let cerebras = "https://api.cerebras.ai/v1";
    for (base, model, key, preserve) in [
        ("https://api.moonshot.ai/v1", "kimi-k2.6", content, false),
        (GO, "kimi-k2.7-code", content, true),
        (GO, "kimi-k3", content, true),
        ("https://api.kimi.ai/coding/v1", "kimi-k3", content, true),
        (GO, "glm-5.3", content, false),
        (GO, "glm-5.4", content, true),
        (TOKEN_PLAN, "glm-5.2", content, true),
        (TOKEN_PLAN, "glm-5.3", content, false),
        (zai, "glm-4.7", content, false),
        (coding, "glm-5.3", content, true),
        (zai, "glm-5.4", content, true),
        (GO, "Qwen/Qwen3.5-35B-A3B", content, false),
        (TOKEN_PLAN, "kimi/kimi-k3.1-pro", content, false),
        (TOKEN_PLAN, "qwen3.7-plus", content, false),
        (TOKEN_PLAN, "qwen4-max", content, true),
        (GO, "qwen3.8-max", content, true),
        (GO, "qwen4-max", content, true),
        ("https://api.minimax.io/v1", "MiniMax-M4", content, false),
        (cerebras, "qwen-3.8-27b", "reasoning", true),
        (cerebras, "inkling-2-small", "reasoning", false),
        (cerebras, "gpt-oss-120b", "reasoning", false),
        (tokenhub, "hy4", content, true),
        (router, "xiaomi/mimo-v2.5-pro", "reasoning", false),
        (router, "xiaomi/mimo-v2.6-pro", "reasoning", true),
        ("https://api.stepfun.ai/v1", "step-5", content, false),
        (
            "https://api.arcee.ai/v1",
            "trinity-large-thinking",
            content,
            false,
        ),
    ] {
        let p = provider(base);
        let mut req = tool_request(model);
        step(&mut req, "a", "plan");
        let body = p.build_body(&req);
        assert_eq!(body["messages"][2][key], "plan", "{model}");
        assert!(p.resends_reasoning(model), "{model}");
        req.messages.push(Arc::new(Message::user("next")));
        let body = p.build_body(&req);
        assert_eq!(body["messages"][2][key] == "plan", preserve, "{model}");
        if !model.starts_with("kimi") {
            step(&mut req, "b", "");
            assert!(
                p.build_body(&req)["messages"][5].get(key).is_none(),
                "{model}"
            );
        }
    }
}

#[test]
fn preservation_switches_affect_old_turns_not_the_active_loop() {
    for (base, model, extra, preserved) in [
        (
            TOKEN_PLAN,
            "qwen4-max",
            json!({"preserve_thinking":false}),
            false,
        ),
        (TOKEN_PLAN, "glm-5.3", json!({"clear_thinking":false}), true),
        (TOKEN_PLAN, "glm-5.2", json!({"clear_thinking":true}), false),
        (
            GO,
            "glm-5.4",
            json!({"thinking":{"clear_thinking":true}}),
            false,
        ),
        (
            GO,
            "glm-5.3",
            json!({"thinking":{"clear_thinking":false}}),
            true,
        ),
        (GO, "qwen3.7-plus", json!({"preserve_thinking":true}), true),
        (GO, "kimi-k2.6", json!({"thinking":{"keep":"all"}}), true),
        (
            GO,
            "kimi-k2.7-code",
            json!({"thinking":{"keep":null}}),
            true,
        ),
        (GO, "hy4", json!({"preserved_thinking":false}), false),
        (
            "https://api.fireworks.ai",
            "minimax-m2",
            json!({"reasoning_history":"preserved"}),
            true,
        ),
    ] {
        let cfg = ProviderConfig {
            base_url: base.into(),
            extra_body: Some(extra),
            ..Default::default()
        };
        let p = OpenAiCompat::new("p", cfg, Default::default(), None, BTreeMap::new()).unwrap();
        let mut req = tool_request(model);
        step(&mut req, "a", "old");
        req.messages.push(Arc::new(Message::user("next")));
        step(&mut req, "b", "new");
        req.messages.push(Arc::new(
            Message::user("state").with_kind(MessageKind::SystemReminder),
        ));
        req.messages.push(Arc::new(
            Message::user("agent finished").with_kind(MessageKind::Injected),
        ));
        let body = p.build_body(&req);
        let messages = &body["messages"];
        assert_eq!(
            messages[2]["reasoning_content"] == "old",
            preserved,
            "{model}"
        );
        assert_eq!(messages[5]["reasoning_content"], "new", "{model}");
    }
}

#[test]
fn no_plaintext_or_placeholder_on_unrelated_models_or_disabled_thinking() {
    for (base, model, disabled) in [
        ("https://api.openai.com/v1", "gpt-5.5", false),
        (
            "https://api.groq.com/openai/v1",
            "openai/gpt-oss-120b",
            false,
        ),
        ("https://api.deepseek.com", "deepseek-r1", false),
        (GO, "gemini-3.1-pro", false),
        (GO, "other-thinking", false),
        (GO, "deepseek-r1", false),
        (GO, "doubao-seed-2.1-pro", false),
        (GO, FLASH, true),
        (TOKEN_PLAN, "qwen4-max", true),
    ] {
        let mut cfg = ProviderConfig {
            base_url: base.into(),
            ..Default::default()
        };
        if disabled {
            cfg.extra_body = Some(json!({"thinking":{"type":"disabled"}, "enable_thinking":false}));
        }
        let p = OpenAiCompat::new("p", cfg, Default::default(), None, BTreeMap::new()).unwrap();
        let mut req = tool_request(model);
        step(&mut req, "a", "private");
        let body = p.build_body(&req);
        assert!(body["messages"][2].get("reasoning_content").is_none());
        assert!(body["messages"][2].get("reasoning").is_none());
        assert!(!body.to_string().contains("private"));
        assert!(!p.resends_reasoning(model));
    }
}

#[test]
fn deepseek_uses_the_three_step_scale_and_pads_thinking_tool_turns() {
    let base = "https://api.deepseek.com";
    assert_eq!(
        body_at(base, "deepseek-v4-pro", Effort::Medium)["reasoning_effort"],
        "high"
    );
    assert_eq!(
        body_at(base, "deepseek-v4-pro", Effort::Max)["reasoning_effort"],
        "max"
    );
    let mut req = tool_request("deepseek-v4-pro");
    req.messages
        .extend(tool_turn("call_1").into_iter().map(std::sync::Arc::new));
    let body = provider(base).build_body(&req);
    assert_eq!(body["messages"][2]["reasoning_content"], ".");
}

#[test]
fn mistral_tool_ids_are_nine_alphanumerics_and_stay_paired() {
    let compat = Compat::for_base_url("https://api.mistral.ai/v1");
    // Already valid: untouched (the id Mistral itself issued).
    assert_eq!(compat.tool_id("aB3dE6gH9"), "aB3dE6gH9");
    for foreign in [
        "call_0fypS1hVX",
        "toolu_01VpEm654HvfMoRcrE3Hgdc6",
        "ee61e87d-25d8-4bad-8e47-02939eb234c5",
        "call|fc.1",
        "x",
    ] {
        let id = compat.tool_id(foreign);
        assert_eq!(id.len(), 9, "{foreign} -> {id}");
        assert!(id.bytes().all(|b| b.is_ascii_alphanumeric()), "{id}");
        assert_eq!(id, compat.tool_id(foreign), "deterministic");
    }
    assert_ne!(compat.tool_id("call_a"), compat.tool_id("call_b"));

    let mut req = request("mistral-large-latest");
    req.messages.extend(
        tool_turn("toolu_01VpEm654HvfMoRcrE3Hgdc6")
            .into_iter()
            .map(std::sync::Arc::new),
    );
    let body = provider("https://api.mistral.ai/v1").build_body(&req);
    let msgs = body["messages"].as_array().expect("messages");
    assert_eq!(
        msgs[2]["tool_calls"][0]["id"], msgs[3]["tool_call_id"],
        "call and result stay paired"
    );
    assert_eq!(msgs[3]["tool_call_id"].as_str().map(str::len), Some(9));
    assert!(body.get("reasoning_effort").is_none());
}

#[test]
fn kimi_code_global_shares_the_kimi_quirks() {
    let kimi = Compat::for_base_url("https://api.kimi.ai/coding/v1");
    assert_eq!(kimi.default_max_tokens, Some(32_768));
    assert!(provider("https://api.kimi.ai/coding/v1").resends_reasoning("kimi-for-coding"));
}

#[test]
fn gpt_oss_reasoning_is_recognized_on_any_gateway() {
    for base in [
        "https://api.groq.com/openai/v1",
        "https://api.cerebras.ai/v1",
    ] {
        assert!(Compat::for_base_url(base).heuristic_reasoning("openai/gpt-oss-120b"));
    }
}
