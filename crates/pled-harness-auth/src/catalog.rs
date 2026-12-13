//! Static login provider descriptor table.

/// The authentication mechanism required by a provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthKind {
    /// OAuth 2.0 authorization code flow with PKCE.
    OAuth,
    /// Static API key credential.
    ApiKey,
    /// Unauthenticated or local endpoint (e.g. Ollama).
    Local,
    /// Authenticated externally through a vendor CLI (e.g. Claude Code, Antigravity).
    ExternalCli,
}

impl AuthKind {
    /// Human-readable label for the authentication kind.
    pub fn label(self) -> &'static str {
        match self {
            Self::OAuth => "OAuth",
            Self::ApiKey => "API key",
            Self::Local => "Local endpoint",
            Self::ExternalCli => "External CLI",
        }
    }
}

/// Static descriptor of a supported login provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoginProvider {
    /// Canonical provider identifier (e.g. `"openai"`).
    pub id: &'static str,
    /// Human-friendly display label (e.g. `"OpenAI"`).
    pub display_name: &'static str,
    /// Required authentication kind.
    pub auth_kind: AuthKind,
    /// Short summary of access requirements or details.
    pub detail: &'static str,
    /// Whether this provider is recommended in login menus.
    pub recommended: bool,
    /// Menu presentation sort order (lower is shown first).
    pub order: u8,
    /// Alternate identifiers or aliases (e.g. `["chatgpt"]`).
    pub aliases: &'static [&'static str],
}

/// Static registry of supported login providers.
pub const LOGIN_PROVIDERS: &[LoginProvider] = &[
    LoginProvider {
        id: "openai",
        display_name: "OpenAI",
        auth_kind: AuthKind::OAuth,
        detail: "ChatGPT Plus/Pro subscription (Codex login)",
        recommended: true,
        order: 1,
        aliases: &["chatgpt", "codex"],
    },
    LoginProvider {
        id: "openai-api",
        display_name: "OpenAI API",
        auth_kind: AuthKind::ApiKey,
        detail: "OPENAI_API_KEY, pay-per-token",
        recommended: false,
        order: 2,
        aliases: &["openai-key", "openai-platform"],
    },
    LoginProvider {
        id: "anthropic",
        display_name: "Anthropic (API key)",
        auth_kind: AuthKind::ApiKey,
        detail: "ANTHROPIC_API_KEY, Claude API, pay-per-token",
        recommended: false,
        order: 3,
        aliases: &["claude-api", "anthropic-api"],
    },
    LoginProvider {
        id: "openrouter",
        display_name: "OpenRouter",
        auth_kind: AuthKind::ApiKey,
        detail: "OPENROUTER_API_KEY, hundreds of models",
        recommended: true,
        order: 4,
        aliases: &["open-router"],
    },
    LoginProvider {
        id: "moonshot",
        display_name: "Kimi (Moonshot)",
        auth_kind: AuthKind::ApiKey,
        detail: "MOONSHOT_API_KEY, Moonshot open platform",
        recommended: false,
        order: 5,
        aliases: &["kimi", "kimi-api", "moonshot-ai"],
    },
    LoginProvider {
        id: "kimi-code",
        display_name: "Kimi Code",
        auth_kind: AuthKind::ApiKey,
        detail: "KIMI_API_KEY, Kimi Code coding plan",
        recommended: false,
        order: 6,
        aliases: &["kimi-coding", "kimi-for-coding"],
    },
    LoginProvider {
        id: "zai",
        display_name: "Z.AI (GLM)",
        auth_kind: AuthKind::ApiKey,
        detail: "ZAI_API_KEY, pay-per-token GLM API",
        recommended: false,
        order: 7,
        aliases: &["z.ai", "zhipu", "glm"],
    },
    LoginProvider {
        id: "zai-coding",
        display_name: "Z.AI Coding Plan",
        auth_kind: AuthKind::ApiKey,
        detail: "ZAI_API_KEY, GLM coding plan subscription",
        recommended: false,
        order: 8,
        aliases: &["glm-coding", "zai-coding-plan"],
    },
    LoginProvider {
        id: "opencode-zen",
        display_name: "OpenCode Zen",
        auth_kind: AuthKind::ApiKey,
        detail: "OPENCODE_API_KEY, curated pay-per-token gateway",
        recommended: false,
        order: 9,
        aliases: &["opencode", "zen"],
    },
    LoginProvider {
        id: "opencode-go",
        display_name: "OpenCode Go",
        auth_kind: AuthKind::ApiKey,
        detail: "OPENCODE_API_KEY, OpenCode Go subscription",
        recommended: false,
        order: 10,
        aliases: &["opencodego"],
    },
    LoginProvider {
        id: "gemini",
        display_name: "Google Gemini",
        auth_kind: AuthKind::ApiKey,
        detail: "GEMINI_API_KEY, Google AI Studio",
        recommended: false,
        order: 11,
        aliases: &["gemini-api", "google", "google-ai-studio"],
    },
    LoginProvider {
        id: "kimi-code-global",
        display_name: "Kimi Code (global)",
        auth_kind: AuthKind::ApiKey,
        detail: "KIMI_GLOBAL_API_KEY, api.kimi.ai coding plan",
        recommended: false,
        order: 12,
        aliases: &["kimi-global", "kimi-code-intl"],
    },
    LoginProvider {
        id: "deepseek",
        display_name: "DeepSeek",
        auth_kind: AuthKind::ApiKey,
        detail: "DEEPSEEK_API_KEY, DeepSeek API",
        recommended: false,
        order: 13,
        aliases: &[],
    },
    LoginProvider {
        id: "xai",
        display_name: "xAI (Grok)",
        auth_kind: AuthKind::ApiKey,
        detail: "XAI_API_KEY, pay-per-token Grok API",
        recommended: false,
        order: 14,
        aliases: &["grok"],
    },
    LoginProvider {
        id: "groq",
        display_name: "Groq",
        auth_kind: AuthKind::ApiKey,
        detail: "GROQ_API_KEY, fast open-model inference",
        recommended: false,
        order: 15,
        aliases: &[],
    },
    LoginProvider {
        id: "cerebras",
        display_name: "Cerebras",
        auth_kind: AuthKind::ApiKey,
        detail: "CEREBRAS_API_KEY, wafer-scale inference",
        recommended: false,
        order: 16,
        aliases: &[],
    },
    LoginProvider {
        id: "mistral",
        display_name: "Mistral",
        auth_kind: AuthKind::ApiKey,
        detail: "MISTRAL_API_KEY, La Plateforme",
        recommended: false,
        order: 17,
        aliases: &["mistral-ai"],
    },
    LoginProvider {
        id: "togetherai",
        display_name: "Together AI",
        auth_kind: AuthKind::ApiKey,
        detail: "TOGETHER_API_KEY, open-model gateway",
        recommended: false,
        order: 18,
        aliases: &["together"],
    },
    LoginProvider {
        id: "fireworks-ai",
        display_name: "Fireworks AI",
        auth_kind: AuthKind::ApiKey,
        detail: "FIREWORKS_API_KEY, open-model gateway",
        recommended: false,
        order: 19,
        aliases: &["fireworks"],
    },
    LoginProvider {
        id: "deepinfra",
        display_name: "DeepInfra",
        auth_kind: AuthKind::ApiKey,
        detail: "DEEPINFRA_API_KEY, open-model gateway",
        recommended: false,
        order: 20,
        aliases: &[],
    },
    LoginProvider {
        id: "nebius",
        display_name: "Nebius Token Factory",
        auth_kind: AuthKind::ApiKey,
        detail: "NEBIUS_API_KEY, open-model gateway",
        recommended: false,
        order: 21,
        aliases: &["nebius-token-factory"],
    },
    LoginProvider {
        id: "chutes",
        display_name: "Chutes",
        auth_kind: AuthKind::ApiKey,
        detail: "CHUTES_API_KEY, decentralized inference",
        recommended: false,
        order: 22,
        aliases: &[],
    },
    LoginProvider {
        id: "synthetic",
        display_name: "Synthetic",
        auth_kind: AuthKind::ApiKey,
        detail: "SYNTHETIC_API_KEY, subscription gateway",
        recommended: false,
        order: 23,
        aliases: &[],
    },
    LoginProvider {
        id: "huggingface",
        display_name: "Hugging Face (router)",
        auth_kind: AuthKind::ApiKey,
        detail: "HF_TOKEN, Inference Providers router",
        recommended: false,
        order: 24,
        aliases: &["hf", "hugging-face"],
    },
    LoginProvider {
        id: "nvidia",
        display_name: "NVIDIA NIM",
        auth_kind: AuthKind::ApiKey,
        detail: "NVIDIA_API_KEY, build.nvidia.com endpoints",
        recommended: false,
        order: 25,
        aliases: &["nim", "nvidia-nim"],
    },
    LoginProvider {
        id: "siliconflow",
        display_name: "SiliconFlow (intl)",
        auth_kind: AuthKind::ApiKey,
        detail: "SILICONFLOW_API_KEY, siliconflow.com",
        recommended: false,
        order: 26,
        aliases: &["silicon-flow"],
    },
    LoginProvider {
        id: "siliconflow-cn",
        display_name: "SiliconFlow (CN)",
        auth_kind: AuthKind::ApiKey,
        detail: "SILICONFLOW_CN_API_KEY, siliconflow.cn",
        recommended: false,
        order: 27,
        aliases: &["siliconflow-china"],
    },
    LoginProvider {
        id: "ollama-cloud",
        display_name: "Ollama Cloud",
        auth_kind: AuthKind::ApiKey,
        detail: "OLLAMA_API_KEY, ollama.com hosted models",
        recommended: false,
        order: 28,
        aliases: &["ollama-turbo"],
    },
    LoginProvider {
        id: "minimax",
        display_name: "MiniMax",
        auth_kind: AuthKind::ApiKey,
        detail: "MINIMAX_API_KEY, pay-per-token, international",
        recommended: false,
        order: 29,
        aliases: &["minimax-intl"],
    },
    LoginProvider {
        id: "minimax-cn",
        display_name: "MiniMax (CN)",
        auth_kind: AuthKind::ApiKey,
        detail: "MINIMAX_CN_API_KEY, pay-per-token, minimaxi.com",
        recommended: false,
        order: 30,
        aliases: &["minimax-china"],
    },
    LoginProvider {
        id: "minimax-coding-plan",
        display_name: "MiniMax Token Plan",
        auth_kind: AuthKind::ApiKey,
        detail: "MINIMAX_CODING_PLAN_API_KEY, subscription, international",
        recommended: false,
        order: 31,
        aliases: &["minimax-plan", "minimax-token-plan"],
    },
    LoginProvider {
        id: "minimax-coding-plan-cn",
        display_name: "MiniMax Token Plan (CN)",
        auth_kind: AuthKind::ApiKey,
        detail: "MINIMAX_CODING_PLAN_CN_API_KEY, subscription, minimaxi.com",
        recommended: false,
        order: 32,
        aliases: &["minimax-plan-cn"],
    },
    LoginProvider {
        id: "alibaba",
        display_name: "Alibaba DashScope (intl)",
        auth_kind: AuthKind::ApiKey,
        detail: "DASHSCOPE_API_KEY, Qwen pay-per-token, international",
        recommended: false,
        order: 33,
        aliases: &["dashscope", "alibaba-intl", "qwen-api"],
    },
    LoginProvider {
        id: "alibaba-cn",
        display_name: "Alibaba DashScope (CN)",
        auth_kind: AuthKind::ApiKey,
        detail: "DASHSCOPE_CN_API_KEY, Qwen pay-per-token, China",
        recommended: false,
        order: 34,
        aliases: &["dashscope-cn", "qwen-api-cn"],
    },
    LoginProvider {
        id: "alibaba-coding-plan",
        display_name: "Alibaba Coding Plan (intl)",
        auth_kind: AuthKind::ApiKey,
        detail: "ALIBABA_CODING_PLAN_API_KEY, sk-sp- key",
        recommended: false,
        order: 35,
        aliases: &["qwen-coding-plan", "dashscope-coding"],
    },
    LoginProvider {
        id: "alibaba-coding-plan-cn",
        display_name: "Alibaba Coding Plan (CN)",
        auth_kind: AuthKind::ApiKey,
        detail: "ALIBABA_CODING_PLAN_CN_API_KEY, sk-sp- key, China",
        recommended: false,
        order: 36,
        aliases: &["qwen-coding-plan-cn", "dashscope-coding-cn"],
    },
    LoginProvider {
        id: "alibaba-token-plan",
        display_name: "Qwen Token Plan (intl)",
        auth_kind: AuthKind::ApiKey,
        detail: "ALIBABA_TOKEN_PLAN_API_KEY, Qwen Token Plan, international",
        recommended: false,
        order: 37,
        aliases: &["qwen-token-plan", "token-plan"],
    },
    LoginProvider {
        id: "alibaba-token-plan-cn",
        display_name: "Qwen Token Plan (CN)",
        auth_kind: AuthKind::ApiKey,
        detail: "ALIBABA_TOKEN_PLAN_CN_API_KEY, Qwen Token Plan, China",
        recommended: false,
        order: 38,
        aliases: &["qwen-token-plan-cn", "token-plan-cn"],
    },
    LoginProvider {
        id: "zhipuai",
        display_name: "Zhipu GLM (CN)",
        auth_kind: AuthKind::ApiKey,
        detail: "ZHIPU_API_KEY, open.bigmodel.cn pay-per-token",
        recommended: false,
        order: 39,
        aliases: &["bigmodel", "zhipuai-cn"],
    },
    LoginProvider {
        id: "zhipuai-coding-plan",
        display_name: "Zhipu GLM Coding Plan (CN)",
        auth_kind: AuthKind::ApiKey,
        detail: "ZHIPU_API_KEY, open.bigmodel.cn coding plan",
        recommended: false,
        order: 40,
        aliases: &["bigmodel-coding", "zhipuai-coding"],
    },
    LoginProvider {
        id: "volcengine-coding-plan",
        display_name: "Volcengine Coding Plan",
        auth_kind: AuthKind::ApiKey,
        detail: "ARK_CODING_PLAN_API_KEY, Ark coding plan",
        recommended: false,
        order: 41,
        aliases: &["volcengine", "ark-coding-plan", "doubao-coding"],
    },
    LoginProvider {
        id: "tencent-token-plan",
        display_name: "Tencent Token Plan (CN)",
        auth_kind: AuthKind::ApiKey,
        detail: "TENCENT_TOKEN_PLAN_API_KEY, sk-tp- key, China",
        recommended: false,
        order: 42,
        aliases: &["tencent", "tokenhub"],
    },
    LoginProvider {
        id: "tencent-token-plan-intl",
        display_name: "Tencent Token Plan (intl)",
        auth_kind: AuthKind::ApiKey,
        detail: "TENCENT_TOKEN_PLAN_INTL_API_KEY, sk-tp- key, international",
        recommended: false,
        order: 43,
        aliases: &["tencent-intl", "tokenhub-intl"],
    },
    LoginProvider {
        id: "stepfun-step-plan",
        display_name: "StepFun Step Plan",
        auth_kind: AuthKind::ApiKey,
        detail: "STEPFUN_API_KEY, Step Plan subscription",
        recommended: false,
        order: 44,
        aliases: &["stepfun", "step-plan"],
    },
    LoginProvider {
        id: "devin",
        display_name: "Devin",
        auth_kind: AuthKind::OAuth,
        detail: "Devin / Cognition account",
        recommended: false,
        order: 45,
        aliases: &["cognition"],
    },
    LoginProvider {
        id: "ollama",
        display_name: "Ollama",
        auth_kind: AuthKind::Local,
        detail: "Local Ollama instance",
        recommended: false,
        order: 46,
        aliases: &[],
    },
    LoginProvider {
        id: "lmstudio",
        display_name: "LM Studio",
        auth_kind: AuthKind::Local,
        detail: "Local LM Studio server",
        recommended: false,
        order: 47,
        aliases: &["lm-studio"],
    },
    LoginProvider {
        id: "custom",
        display_name: "Custom",
        auth_kind: AuthKind::ApiKey,
        detail: "Any OpenAI-compatible base_url",
        recommended: false,
        order: 48,
        aliases: &["openai-compatible", "compat"],
    },
    LoginProvider {
        id: "claude-sub",
        display_name: "Claude subscription (Claude Code)",
        auth_kind: AuthKind::ExternalCli,
        detail: "via Claude Code CLI",
        recommended: false,
        order: 49,
        aliases: &["claude-code"],
    },
    LoginProvider {
        id: "antigravity",
        display_name: "Antigravity",
        auth_kind: AuthKind::ExternalCli,
        detail: "via agy CLI",
        recommended: false,
        order: 50,
        aliases: &["agy"],
    },
];

/// Find a provider descriptor by canonical ID or known alias.
///
/// Input is trimmed and matched case-insensitively against `id` and `aliases`.
pub fn find(id_or_alias: &str) -> Option<&'static LoginProvider> {
    let normalized = id_or_alias.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return None;
    }

    LOGIN_PROVIDERS.iter().find(|p| {
        p.id == normalized
            || p.aliases.iter().any(|&alias| alias == normalized)
            || p.display_name.to_ascii_lowercase() == normalized
    })
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod catalog_tests;
