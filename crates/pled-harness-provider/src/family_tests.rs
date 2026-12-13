use super::model_family;

#[test]
fn known_families_and_variants() {
    let cases = [
        ("claude-opus-5-5", Some("claude")),
        ("claude-sonnet-5-5-low", Some("claude")),
        ("claude-haiku-4-5", Some("claude")),
        ("claude-fable-5-1", Some("claude")),
        ("opus-5-5", Some("claude")),
        ("sonnet-5-5-medium", Some("claude")),
        ("haiku-4-5-low", Some("claude")),
        ("fable-5", Some("claude")),
        ("anthropic/claude-opus-5-5", Some("claude")),
        ("antigravity/claude-opus-5-5-high", Some("claude")),
        ("openrouter/anthropic/claude-sonnet-5-5-low", Some("claude")),
        ("gemini-4-neon-high", Some("gemini")),
        ("gemini-4-carbon-medium", Some("gemini")),
        ("gemini-4-hydrogen-low", Some("gemini")),
        ("gemini-pro-orchestrator", Some("gemini")),
        ("gemini-pro-orchestrator-argon", Some("gemini")),
        ("google/gemini-3.1-pro-preview-xhigh", Some("gemini")),
        ("gpt-6.2-sol", Some("gpt")),
        ("gpt-5.4-xhigh", Some("gpt")),
        ("openai/gpt-5.5", Some("gpt")),
        ("o1", Some("gpt")),
        ("o3-mini-high", Some("gpt")),
        ("openai/o4-mini-low", Some("gpt")),
        ("deepseek-v4.1-flash", Some("deepseek")),
        ("deepseek-ai/DeepSeek-V3.1", Some("deepseek")),
        ("deepseek.v3.2", Some("deepseek")),
        ("glm-5.3-flash", Some("glm")),
        ("zai-org/GLM-4.5V", Some("glm")),
        ("kimi-k3", Some("kimi")),
        ("moonshotai/kimi-k2.5", Some("kimi")),
        ("qwen3.7-max", Some("qwen")),
        ("Qwen/Qwen3-Coder-30B-A3B-Instruct", Some("qwen")),
        ("grok-4.5", Some("grok")),
        ("x-ai/grok-4.20", Some("grok")),
        ("mistralai/mistral-large-2407", Some("mistral")),
        ("devstral-small-2505", Some("mistral")),
        ("codestral-latest", Some("mistral")),
        ("minimax-m2.7", Some("minimax")),
        ("MiniMaxAI/MiniMax-M2.1", Some("minimax")),
        ("meta-llama/llama-4-maverick", Some("llama")),
        ("llama-3.1-nemotron-ultra-253b-v1", Some("llama")),
    ];
    for (id, expected) in cases {
        assert_eq!(model_family(id), expected, "id={id}");
    }
}

#[test]
fn unknown_and_empty_ids_return_none() {
    for id in [
        "",
        "   ",
        "swe-2-1",
        "devin/swe-2-1",
        "step-5-preview",
        "omni-2",
        "gemma-4-31b",
    ] {
        assert_eq!(model_family(id), None, "id={id}");
    }
}

#[test]
fn provider_agnostic_matching() {
    assert_eq!(
        model_family("antigravity/claude-opus-5-5-high"),
        model_family("anthropic/claude-haiku-4-5-low")
    );
    assert_eq!(
        model_family("antigravity/gemini-4-carbon-medium"),
        model_family("antigravity/gemini-pro-orchestrator-argon")
    );
    assert_ne!(model_family("claude-opus-5-5"), model_family("gpt-6.2-sol"));
}
