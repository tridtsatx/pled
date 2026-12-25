import SwiftUI

/// Mirror of `crates/pled-harness-types/src/brand.rs` for provider badges in iOS RC.
enum PledBrandIcons {
    private static let byId: [String: String] = [
        "openai": "openai",
        "openai-api": "openai",
        "chatgpt": "openai",
        "codex": "openai",
        "openrouter": "openrouter",
        "moonshot": "moonshot",
        "kimi": "kimi",
        "kimi-code": "kimi",
        "kimi-code-global": "kimi",
        "zai": "zai",
        "zai-coding": "zai",
        "zhipuai": "zhipu",
        "zhipuai-coding-plan": "zhipu",
        "opencode": "opencode",
        "opencode-zen": "opencode",
        "opencode-go": "opencode",
        "gemini": "gemini",
        "google": "gemini",
        "antigravity": "antigravity",
        "agy": "antigravity",
        "anthropic": "anthropic",
        "claude": "claude",
        "claude-sub": "claude",
        "claude-code": "claude",
        "ollama": "ollama",
        "ollama-cloud": "ollama",
        "lmstudio": "lmstudio",
        "devin": "devin",
        "deepseek": "deepseek",
        "xai": "xai",
        "groq": "groq",
        "cerebras": "cerebras",
        "mistral": "mistral",
        "togetherai": "together",
        "fireworks-ai": "fireworks",
        "deepinfra": "deepinfra",
        "nebius": "nebius",
        "chutes": "chutes",
        "huggingface": "huggingface",
        "nvidia": "nvidia",
        "siliconflow": "siliconcloud",
        "siliconflow-cn": "siliconcloud",
        "minimax": "minimax",
        "minimax-cn": "minimax",
        "minimax-coding-plan": "minimax",
        "minimax-coding-plan-cn": "minimax",
        "qwen": "qwen",
        "alibaba": "qwen",
        "alibaba-cn": "qwen",
        "alibaba-coding-plan": "qwen",
        "alibaba-coding-plan-cn": "qwen",
        "alibaba-token-plan": "qwen",
        "alibaba-token-plan-cn": "qwen",
        "volcengine": "volcengine",
        "volcengine-coding-plan": "volcengine",
        "tencent-token-plan": "tencent",
        "tencent-token-plan-intl": "tencent",
        "stepfun": "stepfun",
        "stepfun-step-plan": "stepfun",
    ]

    private static let knownKeys: [String] = [
        "anthropic",
        "antigravity",
        "cerebras",
        "chutes",
        "claude",
        "deepinfra",
        "deepseek",
        "devin",
        "fireworks",
        "gemini",
        "groq",
        "huggingface",
        "kimi",
        "lmstudio",
        "minimax",
        "mistral",
        "moonshot",
        "nebius",
        "nvidia",
        "ollama",
        "openai",
        "opencode",
        "openrouter",
        "qwen",
        "siliconcloud",
        "stepfun",
        "tencent",
        "together",
        "volcengine",
        "xai",
        "zai",
        "zhipu",
    ]

    static func iconKey(for provider: String?) -> String? {
        guard let raw = provider?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(), !raw.isEmpty else {
            return nil
        }
        if let direct = byId[raw] { return direct }
        for (id, key) in byId where raw.hasPrefix("\(id)-") || raw.hasPrefix("\(id)_") {
            return key
        }
        return knownKeys.first { raw.contains($0) }
    }
}

/// Compact monochrome provider brand glyph (uses bundled SVG asset when present, else neutral badge/cloud).
struct ProviderBrandIcon: View {
    let provider: String?
    var size: CGFloat = 14
    var color: Color = PledTheme.dim

    var body: some View {
        if let key = PledBrandIcons.iconKey(for: provider) {
            ZStack {
                RoundedRectangle(cornerRadius: 3, style: .continuous)
                    .strokeBorder(color.opacity(0.45), lineWidth: 1)
                Text(String(key.prefix(2)).uppercased())
                    .font(.system(size: max(6.5, size * 0.44), weight: .bold, design: .monospaced))
                    .foregroundStyle(color)
                    .minimumScaleFactor(0.6)
            }
            .frame(width: size, height: size)
            .accessibilityHidden(true)
        } else {
            Image(systemName: "cloud")
                .font(.system(size: size * 0.85, weight: .regular))
                .foregroundStyle(color)
                .frame(width: size, height: size)
                .accessibilityHidden(true)
        }
    }
}
