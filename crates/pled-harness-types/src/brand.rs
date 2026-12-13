//! Which brand icon a provider gets. One table, read by every client: the
//! provider's id first (a builtin, or a custom entry named after its vendor),
//! then the host of its `base_url` (a custom `Qwen` entry on the Qwen Token
//! Plan endpoint gets the Qwen icon). `None` keeps the generic icon.
//!
//! Keys are the file stems of the lobe-icons set (MIT, lobehub/lobe-icons) the
//! GUI embeds, see `pled-harness-gui/assets/icons/brand`.

/// Provider id (lower case) -> icon key.
const BY_ID: &[(&str, &str)] = &[
    ("openai", "openai"),
    ("openai-api", "openai"),
    ("chatgpt", "openai"),
    ("codex", "openai"),
    ("openrouter", "openrouter"),
    ("moonshot", "moonshot"),
    ("kimi", "kimi"),
    ("kimi-code", "kimi"),
    ("kimi-code-global", "kimi"),
    ("zai", "zai"),
    ("zai-coding", "zai"),
    ("zhipuai", "zhipu"),
    ("zhipuai-coding-plan", "zhipu"),
    ("opencode", "opencode"),
    ("opencode-zen", "opencode"),
    ("opencode-go", "opencode"),
    ("gemini", "gemini"),
    ("google", "gemini"),
    ("antigravity", "antigravity"),
    ("agy", "antigravity"),
    ("anthropic", "anthropic"),
    ("claude", "claude"),
    ("claude-sub", "claude"),
    ("claude-code", "claude"),
    ("ollama", "ollama"),
    ("ollama-cloud", "ollama"),
    ("lmstudio", "lmstudio"),
    ("devin", "devin"),
    ("deepseek", "deepseek"),
    ("xai", "xai"),
    ("groq", "groq"),
    ("cerebras", "cerebras"),
    ("mistral", "mistral"),
    ("togetherai", "together"),
    ("fireworks-ai", "fireworks"),
    ("deepinfra", "deepinfra"),
    ("nebius", "nebius"),
    ("chutes", "chutes"),
    ("huggingface", "huggingface"),
    ("nvidia", "nvidia"),
    ("siliconflow", "siliconcloud"),
    ("siliconflow-cn", "siliconcloud"),
    ("minimax", "minimax"),
    ("minimax-cn", "minimax"),
    ("minimax-coding-plan", "minimax"),
    ("minimax-coding-plan-cn", "minimax"),
    ("qwen", "qwen"),
    ("alibaba", "qwen"),
    ("alibaba-cn", "qwen"),
    ("alibaba-coding-plan", "qwen"),
    ("alibaba-coding-plan-cn", "qwen"),
    ("alibaba-token-plan", "qwen"),
    ("alibaba-token-plan-cn", "qwen"),
    ("volcengine", "volcengine"),
    ("volcengine-coding-plan", "volcengine"),
    ("tencent-token-plan", "tencent"),
    ("tencent-token-plan-intl", "tencent"),
    ("stepfun", "stepfun"),
    ("stepfun-step-plan", "stepfun"),
];

/// Host (itself or any subdomain of it) -> icon key.
const BY_HOST: &[(&str, &str)] = &[
    ("api.openai.com", "openai"),
    ("openrouter.ai", "openrouter"),
    ("moonshot.ai", "moonshot"),
    ("moonshot.cn", "moonshot"),
    ("kimi.com", "kimi"),
    ("kimi.ai", "kimi"),
    ("z.ai", "zai"),
    ("bigmodel.cn", "zhipu"),
    ("opencode.ai", "opencode"),
    ("generativelanguage.googleapis.com", "gemini"),
    ("anthropic.com", "anthropic"),
    ("ollama.com", "ollama"),
    ("deepseek.com", "deepseek"),
    ("x.ai", "xai"),
    ("groq.com", "groq"),
    ("cerebras.ai", "cerebras"),
    ("mistral.ai", "mistral"),
    ("together.xyz", "together"),
    ("together.ai", "together"),
    ("fireworks.ai", "fireworks"),
    ("deepinfra.com", "deepinfra"),
    ("nebius.com", "nebius"),
    ("chutes.ai", "chutes"),
    ("huggingface.co", "huggingface"),
    ("nvidia.com", "nvidia"),
    ("siliconflow.com", "siliconcloud"),
    ("siliconflow.cn", "siliconcloud"),
    ("minimax.io", "minimax"),
    ("minimaxi.com", "minimax"),
    ("aliyuncs.com", "qwen"),
    ("qwencloudapi.com", "qwen"),
    ("qianwenaiapi.com", "qwen"),
    ("volces.com", "volcengine"),
    ("tencentmaas.com", "tencent"),
    ("tencentcloudmaas.com", "tencent"),
    ("stepfun.ai", "stepfun"),
    ("stepfun.com", "stepfun"),
];

/// The icon key of provider `id` whose endpoint is `base_url`, if it has a
/// brand. The id wins over the host: `opencode` on a proxy is still opencode.
pub fn icon_key(id: &str, base_url: Option<&str>) -> Option<&'static str> {
    let id = id.trim().to_ascii_lowercase();
    if let Some((_, key)) = BY_ID.iter().find(|(known, _)| *known == id) {
        return Some(key);
    }
    let host = host_of(base_url?)?;
    BY_HOST
        .iter()
        .find(|(suffix, _)| {
            host == *suffix
                || host
                    .strip_suffix(suffix)
                    .is_some_and(|rest| rest.ends_with('.'))
        })
        .map(|(_, key)| *key)
}

/// Icon key -> the vendor's name, for a group header over several providers of one vendor.
const VENDOR_NAMES: &[(&str, &str)] = &[
    ("openai", "OpenAI"),
    ("openrouter", "OpenRouter"),
    ("moonshot", "Moonshot AI"),
    ("kimi", "Kimi (Moonshot AI)"),
    ("zai", "Z.ai (Zhipu)"),
    ("zhipu", "Zhipu AI"),
    ("opencode", "OpenCode"),
    ("gemini", "Google"),
    ("antigravity", "Antigravity"),
    ("anthropic", "Anthropic"),
    ("claude", "Claude"),
    ("ollama", "Ollama"),
    ("lmstudio", "LM Studio"),
    ("devin", "Devin"),
    ("deepseek", "DeepSeek"),
    ("xai", "xAI"),
    ("groq", "Groq"),
    ("cerebras", "Cerebras"),
    ("mistral", "Mistral"),
    ("together", "Together AI"),
    ("fireworks", "Fireworks AI"),
    ("deepinfra", "DeepInfra"),
    ("nebius", "Nebius"),
    ("chutes", "Chutes"),
    ("huggingface", "Hugging Face"),
    ("nvidia", "NVIDIA"),
    ("siliconcloud", "SiliconFlow"),
    ("minimax", "MiniMax"),
    ("qwen", "Alibaba Qwen"),
    ("volcengine", "Volcengine"),
    ("tencent", "Tencent"),
    ("stepfun", "StepFun"),
];

/// Sub-brands folded into their vendor's key, so one vendor's providers share a group.
const SAME_VENDOR: &[(&str, &str)] = &[
    ("moonshot", "kimi"),
    ("claude", "anthropic"),
    ("zhipu", "zai"),
    ("antigravity", "gemini"),
];

/// The vendor key behind icon `key`: itself, or the vendor a sub-brand belongs to.
pub fn vendor_of(key: &str) -> &str {
    SAME_VENDOR
        .iter()
        .find(|(brand, _)| *brand == key)
        .map_or(key, |(_, vendor)| vendor)
}

/// The vendor name behind icon `key` (an [`icon_key`] result).
pub fn vendor_name(key: &str) -> Option<&'static str> {
    VENDOR_NAMES
        .iter()
        .find(|(known, _)| *known == key)
        .map(|(_, name)| *name)
}

/// Every key [`icon_key`] can return, for the clients' asset tables.
pub fn icon_keys() -> impl Iterator<Item = &'static str> {
    BY_ID.iter().chain(BY_HOST).map(|(_, key)| *key)
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let host = authority.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
#[path = "brand_tests.rs"]
mod brand_tests;
