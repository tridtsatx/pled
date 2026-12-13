use pled_harness_types::{Effort, ModelInfo, ModelKind, ModelRoute};

use super::{MAX_LISTED_MODELS, render_models, resolve_effort, resolve_model};
use crate::ToolError;

fn model(route: &str, display: &str) -> ModelInfo {
    let (provider, id) = route.split_once('/').unwrap();
    ModelInfo {
        route: ModelRoute::new(provider, id),
        display_name: display.to_string(),
        context_window: Some(200_000),
        supports_reasoning: true,
        ..ModelInfo::default()
    }
}

fn catalog() -> Vec<ModelInfo> {
    vec![
        model("opencode/step-5-preview", "Step 5 Preview"),
        model(
            "openrouter/deepseek/deepseek-v4.1-flash",
            "DeepSeek V4.1 Flash",
        ),
        model("zai/glm-5.3-flash", "GLM 5.3 Flash"),
        model("zai/glm-5.3", "GLM 5.3"),
        model("opencode/glm-5.3-flash", "GLM 5.3 Flash"),
    ]
}

fn lossy(s: &str) -> Option<ModelRoute> {
    ModelRoute::parse_lossy(s)
}

fn refusal(err: ToolError) -> String {
    match err {
        ToolError::InvalidInput(msg) => msg,
        other => panic!("expected InvalidInput, got {other:?}"),
    }
}

#[test]
fn a_spoken_name_resolves_to_its_unique_model() {
    let models = catalog();
    for (wanted, route) in [
        ("step 5 preview", "opencode/step-5-preview"),
        (
            "deepseek v4.1 flash",
            "openrouter/deepseek/deepseek-v4.1-flash",
        ),
        (
            "DeepSeek-V4.1-Flash",
            "openrouter/deepseek/deepseek-v4.1-flash",
        ),
        ("zai/glm-5.3", "zai/glm-5.3"),
    ] {
        let (got, info) = resolve_model(&models, wanted, lossy).unwrap();
        assert_eq!(got.to_string(), route, "{wanted}");
        assert!(info.is_some());
    }
}

#[test]
fn an_exact_normalized_name_beats_a_containing_one() {
    // "glm 5.3" is contained in every glm row, but equals only `zai/glm-5.3`.
    let (got, _) = resolve_model(&catalog(), "glm 5.3", lossy).unwrap();
    assert_eq!(got.to_string(), "zai/glm-5.3");
}

#[test]
fn an_ambiguous_name_is_refused_with_the_candidates() {
    let msg = refusal(resolve_model(&catalog(), "glm 5.3 flash", lossy).unwrap_err());
    assert!(msg.contains("zai/glm-5.3-flash"), "{msg}");
    assert!(msg.contains("opencode/glm-5.3-flash"), "{msg}");
    assert!(!msg.contains("zai/glm-5.3,"), "{msg}");
}

#[test]
fn an_unknown_name_is_refused_with_at_most_eight_closest() {
    let mut models = catalog();
    for i in 0..20 {
        models.push(model(&format!("p/flash-{i}"), "Flash"));
    }
    let msg = refusal(resolve_model(&models, "gemini flash", lossy).unwrap_err());
    assert!(msg.contains("unknown model 'gemini flash'"), "{msg}");
    assert!(msg.contains("Closest:"), "{msg}");
    assert!(msg.contains("(+"), "the rest is counted, not listed: {msg}");
    let listed = msg.matches("flash").count();
    assert!(listed <= 9, "{msg}");
    assert!(msg.contains("agent models"), "{msg}");
}

#[test]
fn an_unlisted_route_is_taken_only_when_its_provider_lists_nothing() {
    let models = catalog();
    let (got, info) = resolve_model(&models, "local/llama-9", lossy).unwrap();
    assert_eq!(got, ModelRoute::new("local", "llama-9"));
    assert!(info.is_none());
    // A provider with a catalog does not accept an id it does not list.
    assert!(resolve_model(&models, "zai/glm-9", lossy).is_err());
}

#[test]
fn non_chat_models_are_not_candidates() {
    let mut embed = model("zai/embedding-3", "Embedding 3");
    embed.kind = ModelKind::Embedding;
    assert!(resolve_model(&[embed], "embedding 3", lossy).is_err());
}

#[test]
fn effort_is_checked_against_the_models_levels() {
    let mut pro = model("openai/gpt-5-pro", "GPT-5 Pro");
    pro.supported_efforts = Some(vec![Effort::High]);
    assert_eq!(
        resolve_effort("high", Some(&pro.route), Some(&pro)).unwrap(),
        Effort::High
    );
    let msg = refusal(resolve_effort("low", Some(&pro.route), Some(&pro)).unwrap_err());
    assert!(msg.contains("supported: high"), "{msg}");

    let any = model("zai/glm-5.3", "GLM 5.3");
    assert_eq!(
        resolve_effort("xhigh", None, Some(&any)).unwrap(),
        Effort::XHigh
    );

    let mut flat = model("zai/glm-5.3-flash", "GLM 5.3 Flash");
    flat.supports_reasoning = false;
    let msg = refusal(resolve_effort("high", None, Some(&flat)).unwrap_err());
    assert!(msg.contains("no reasoning-effort control"), "{msg}");

    // Nothing known about the model: only the spelling is checked.
    assert_eq!(resolve_effort("max", None, None).unwrap(), Effort::Max);
    let msg = refusal(resolve_effort("turbo", None, None).unwrap_err());
    assert!(msg.contains("low/medium/high/xhigh/max"), "{msg}");
}

#[test]
fn the_listing_is_bounded_and_filtered() {
    let mut models = Vec::new();
    for i in 0..(MAX_LISTED_MODELS + 5) {
        models.push(model(&format!("p/model-{i}"), "M"));
    }
    let out = render_models(&models, None);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), MAX_LISTED_MODELS + 1, "{out}");
    assert_eq!(
        lines.last().copied(),
        Some("5 more — narrow with query"),
        "{out}"
    );
    assert!(lines[0].starts_with("p/model-0 · ctx 200k · effort low/medium/high/xhigh/max"));

    let out = render_models(&catalog(), Some("glm flash"));
    assert_eq!(out.lines().count(), 2, "{out}");
    assert!(out.lines().all(|l| l.contains("glm-5.3-flash")), "{out}");

    assert_eq!(
        render_models(&catalog(), Some("nothing")),
        "No models match 'nothing'."
    );
}
