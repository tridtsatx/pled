//! Lightweight static metadata for builtin providers (ids, env vars, hosts) so
//! thin frontends (`pled` CLI setup/report) avoid linking `pled-harness-provider`.
//! Parity with `pled-harness-provider::builtin_providers()` is enforced by unit test.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltinProviderMeta {
    pub id: &'static str,
    pub api_key_env: Option<&'static str>,
    pub hosts: &'static [&'static str],
}

impl BuiltinProviderMeta {
    /// Non-blank API key value read from this provider's environment variable.
    pub fn env_key(&self) -> Option<String> {
        let name = self.api_key_env?;
        let value = std::env::var(name).ok()?;
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }
}

static BUILTIN_PROVIDER_METAS: &[BuiltinProviderMeta] = &[
    BuiltinProviderMeta {
        id: "openai",
        api_key_env: None,
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "openai-api",
        api_key_env: Some("OPENAI_API_KEY"),
        hosts: &["api.openai.com"],
    },
    BuiltinProviderMeta {
        id: "anthropic",
        api_key_env: Some("ANTHROPIC_API_KEY"),
        hosts: &["api.anthropic.com"],
    },
    BuiltinProviderMeta {
        id: "openrouter",
        api_key_env: Some("OPENROUTER_API_KEY"),
        hosts: &["openrouter.ai"],
    },
    BuiltinProviderMeta {
        id: "moonshot",
        api_key_env: Some("MOONSHOT_API_KEY"),
        hosts: &["api.moonshot.ai", "api.moonshot.cn"],
    },
    BuiltinProviderMeta {
        id: "kimi-code",
        api_key_env: Some("KIMI_API_KEY"),
        hosts: &["api.kimi.com"],
    },
    BuiltinProviderMeta {
        id: "zai",
        api_key_env: Some("ZAI_API_KEY"),
        hosts: &["api.z.ai", "open.bigmodel.cn"],
    },
    BuiltinProviderMeta {
        id: "zai-coding",
        api_key_env: Some("ZAI_API_KEY"),
        hosts: &["api.z.ai", "open.bigmodel.cn"],
    },
    BuiltinProviderMeta {
        id: "opencode-zen",
        api_key_env: Some("OPENCODE_API_KEY"),
        hosts: &["opencode.ai"],
    },
    BuiltinProviderMeta {
        id: "opencode-go",
        api_key_env: Some("OPENCODE_API_KEY"),
        hosts: &["opencode.ai"],
    },
    BuiltinProviderMeta {
        id: "gemini",
        api_key_env: Some("GEMINI_API_KEY"),
        hosts: &["generativelanguage.googleapis.com"],
    },
    BuiltinProviderMeta {
        id: "ollama",
        api_key_env: None,
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "lmstudio",
        api_key_env: None,
        hosts: &[],
    },
    // PLAN_PROVIDERS
    BuiltinProviderMeta {
        id: "kimi-code-global",
        api_key_env: Some("KIMI_GLOBAL_API_KEY"),
        hosts: &["api.kimi.ai"],
    },
    BuiltinProviderMeta {
        id: "zhipuai-coding-plan",
        api_key_env: Some("ZHIPU_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "minimax-coding-plan",
        api_key_env: Some("MINIMAX_CODING_PLAN_API_KEY"),
        hosts: &["api.minimax.io"],
    },
    BuiltinProviderMeta {
        id: "minimax-coding-plan-cn",
        api_key_env: Some("MINIMAX_CODING_PLAN_CN_API_KEY"),
        hosts: &["api.minimaxi.com"],
    },
    BuiltinProviderMeta {
        id: "alibaba-coding-plan",
        api_key_env: Some("ALIBABA_CODING_PLAN_API_KEY"),
        hosts: &["coding-intl.dashscope.aliyuncs.com"],
    },
    BuiltinProviderMeta {
        id: "alibaba-coding-plan-cn",
        api_key_env: Some("ALIBABA_CODING_PLAN_CN_API_KEY"),
        hosts: &["coding.dashscope.aliyuncs.com"],
    },
    BuiltinProviderMeta {
        id: "alibaba-token-plan",
        api_key_env: Some("ALIBABA_TOKEN_PLAN_API_KEY"),
        hosts: &[
            "token-plan.maas.qwencloudapi.com",
            "token-plan.ap-southeast-1.maas.aliyuncs.com",
        ],
    },
    BuiltinProviderMeta {
        id: "alibaba-token-plan-cn",
        api_key_env: Some("ALIBABA_TOKEN_PLAN_CN_API_KEY"),
        hosts: &[
            "token-plan.maas.qianwenaiapi.com",
            "token-plan.cn-beijing.maas.aliyuncs.com",
        ],
    },
    BuiltinProviderMeta {
        id: "volcengine-coding-plan",
        api_key_env: Some("ARK_CODING_PLAN_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "tencent-token-plan",
        api_key_env: Some("TENCENT_TOKEN_PLAN_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "tencent-token-plan-intl",
        api_key_env: Some("TENCENT_TOKEN_PLAN_INTL_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "stepfun-step-plan",
        api_key_env: Some("STEPFUN_API_KEY"),
        hosts: &[],
    },
    // GATEWAY_PROVIDERS
    BuiltinProviderMeta {
        id: "deepseek",
        api_key_env: Some("DEEPSEEK_API_KEY"),
        hosts: &["api.deepseek.com"],
    },
    BuiltinProviderMeta {
        id: "xai",
        api_key_env: Some("XAI_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "groq",
        api_key_env: Some("GROQ_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "cerebras",
        api_key_env: Some("CEREBRAS_API_KEY"),
        hosts: &["api.cerebras.ai"],
    },
    BuiltinProviderMeta {
        id: "mistral",
        api_key_env: Some("MISTRAL_API_KEY"),
        hosts: &["api.mistral.ai"],
    },
    BuiltinProviderMeta {
        id: "togetherai",
        api_key_env: Some("TOGETHER_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "fireworks-ai",
        api_key_env: Some("FIREWORKS_API_KEY"),
        hosts: &["api.fireworks.ai"],
    },
    BuiltinProviderMeta {
        id: "deepinfra",
        api_key_env: Some("DEEPINFRA_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "nebius",
        api_key_env: Some("NEBIUS_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "chutes",
        api_key_env: Some("CHUTES_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "synthetic",
        api_key_env: Some("SYNTHETIC_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "huggingface",
        api_key_env: Some("HF_TOKEN"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "nvidia",
        api_key_env: Some("NVIDIA_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "siliconflow",
        api_key_env: Some("SILICONFLOW_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "siliconflow-cn",
        api_key_env: Some("SILICONFLOW_CN_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "ollama-cloud",
        api_key_env: Some("OLLAMA_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "minimax",
        api_key_env: Some("MINIMAX_API_KEY"),
        hosts: &["api.minimax.io"],
    },
    BuiltinProviderMeta {
        id: "minimax-cn",
        api_key_env: Some("MINIMAX_CN_API_KEY"),
        hosts: &["api.minimaxi.com"],
    },
    BuiltinProviderMeta {
        id: "alibaba",
        api_key_env: Some("DASHSCOPE_API_KEY"),
        hosts: &["dashscope-intl.aliyuncs.com", "dashscope-us.aliyuncs.com"],
    },
    BuiltinProviderMeta {
        id: "alibaba-cn",
        api_key_env: Some("DASHSCOPE_CN_API_KEY"),
        hosts: &["dashscope.aliyuncs.com"],
    },
    BuiltinProviderMeta {
        id: "zhipuai",
        api_key_env: Some("ZHIPU_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "deepgram",
        api_key_env: Some("DEEPGRAM_API_KEY"),
        hosts: &[],
    },
    BuiltinProviderMeta {
        id: "elevenlabs",
        api_key_env: Some("ELEVENLABS_API_KEY"),
        hosts: &[],
    },
];

pub fn builtin_provider_metas() -> &'static [BuiltinProviderMeta] {
    BUILTIN_PROVIDER_METAS
}

/// The builtin provider id serving `base_url`, matched on lower-cased host.
pub fn builtin_id_for_base_url(base_url: &str) -> Option<&'static str> {
    let host = host_of(base_url);
    BUILTIN_PROVIDER_METAS
        .iter()
        .find(|b| b.hosts.contains(&host.as_str()))
        .map(|b| b.id)
}

fn host_of(url: &str) -> String {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    let host = authority.split(':').next().unwrap_or("");
    host.to_ascii_lowercase()
}
