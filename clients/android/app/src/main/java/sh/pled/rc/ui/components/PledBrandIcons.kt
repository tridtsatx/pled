package sh.pled.rc.ui.components

import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import sh.pled.rc.R
import sh.pled.rc.ui.theme.PledTheme

/**
 * Mirror of `crates/pled-harness-types/src/brand.rs` and the embedded lobe-icons
 * SVGs in `crates/pled-harness-gui/assets/icons/brand/`.
 */
object PledBrandIcons {
    private val BY_ID: Map<String, String> = mapOf(
        "openai" to "openai",
        "openai-api" to "openai",
        "chatgpt" to "openai",
        "codex" to "openai",
        "openrouter" to "openrouter",
        "moonshot" to "moonshot",
        "kimi" to "kimi",
        "kimi-code" to "kimi",
        "kimi-code-global" to "kimi",
        "zai" to "zai",
        "zai-coding" to "zai",
        "zhipuai" to "zhipu",
        "zhipuai-coding-plan" to "zhipu",
        "opencode" to "opencode",
        "opencode-zen" to "opencode",
        "opencode-go" to "opencode",
        "gemini" to "gemini",
        "google" to "gemini",
        "antigravity" to "antigravity",
        "agy" to "antigravity",
        "anthropic" to "anthropic",
        "claude" to "claude",
        "claude-sub" to "claude",
        "claude-code" to "claude",
        "ollama" to "ollama",
        "ollama-cloud" to "ollama",
        "lmstudio" to "lmstudio",
        "devin" to "devin",
        "deepseek" to "deepseek",
        "xai" to "xai",
        "groq" to "groq",
        "cerebras" to "cerebras",
        "mistral" to "mistral",
        "togetherai" to "together",
        "fireworks-ai" to "fireworks",
        "deepinfra" to "deepinfra",
        "nebius" to "nebius",
        "chutes" to "chutes",
        "huggingface" to "huggingface",
        "nvidia" to "nvidia",
        "siliconflow" to "siliconcloud",
        "siliconflow-cn" to "siliconcloud",
        "minimax" to "minimax",
        "minimax-cn" to "minimax",
        "minimax-coding-plan" to "minimax",
        "minimax-coding-plan-cn" to "minimax",
        "qwen" to "qwen",
        "alibaba" to "qwen",
        "alibaba-cn" to "qwen",
        "alibaba-coding-plan" to "qwen",
        "alibaba-coding-plan-cn" to "qwen",
        "alibaba-token-plan" to "qwen",
        "alibaba-token-plan-cn" to "qwen",
        "volcengine" to "volcengine",
        "volcengine-coding-plan" to "volcengine",
        "tencent-token-plan" to "tencent",
        "tencent-token-plan-intl" to "tencent",
        "stepfun" to "stepfun",
        "stepfun-step-plan" to "stepfun",
    )

    private val DRAWABLE_BY_KEY: Map<String, Int> = mapOf(
        "anthropic" to R.drawable.ic_brand_anthropic,
        "antigravity" to R.drawable.ic_brand_antigravity,
        "cerebras" to R.drawable.ic_brand_cerebras,
        "chutes" to R.drawable.ic_brand_chutes,
        "claude" to R.drawable.ic_brand_claude,
        "deepinfra" to R.drawable.ic_brand_deepinfra,
        "deepseek" to R.drawable.ic_brand_deepseek,
        "devin" to R.drawable.ic_brand_devin,
        "fireworks" to R.drawable.ic_brand_fireworks,
        "gemini" to R.drawable.ic_brand_gemini,
        "groq" to R.drawable.ic_brand_groq,
        "huggingface" to R.drawable.ic_brand_huggingface,
        "kimi" to R.drawable.ic_brand_kimi,
        "lmstudio" to R.drawable.ic_brand_lmstudio,
        "minimax" to R.drawable.ic_brand_minimax,
        "mistral" to R.drawable.ic_brand_mistral,
        "moonshot" to R.drawable.ic_brand_moonshot,
        "nebius" to R.drawable.ic_brand_nebius,
        "nvidia" to R.drawable.ic_brand_nvidia,
        "ollama" to R.drawable.ic_brand_ollama,
        "openai" to R.drawable.ic_brand_openai,
        "opencode" to R.drawable.ic_brand_opencode,
        "openrouter" to R.drawable.ic_brand_openrouter,
        "qwen" to R.drawable.ic_brand_qwen,
        "siliconcloud" to R.drawable.ic_brand_siliconcloud,
        "stepfun" to R.drawable.ic_brand_stepfun,
        "tencent" to R.drawable.ic_brand_tencent,
        "together" to R.drawable.ic_brand_together,
        "volcengine" to R.drawable.ic_brand_volcengine,
        "xai" to R.drawable.ic_brand_xai,
        "zai" to R.drawable.ic_brand_zai,
        "zhipu" to R.drawable.ic_brand_zhipu,
    )

    fun brandIconKey(provider: String?): String? {
        val raw = provider?.trim()?.lowercase()?.takeIf { it.isNotEmpty() } ?: return null
        BY_ID[raw]?.let { return it }
        // Fallback prefix/substring matching for custom provider names (e.g. "openrouter-eu", "my-qwen").
        return BY_ID.entries.firstOrNull { (id, _) -> raw.startsWith("$id-") || raw.startsWith("${id}_") }?.value
            ?: DRAWABLE_BY_KEY.keys.firstOrNull { key -> raw.contains(key) }
    }

    fun drawableRes(provider: String?): Int? =
        brandIconKey(provider)?.let { DRAWABLE_BY_KEY[it] }
}

@Composable
fun ProviderBrandIcon(
    provider: String?,
    modifier: Modifier = Modifier,
    size: Dp = 14.dp,
    tint: Color = PledTheme.colors.fgDim,
) {
    val res = PledBrandIcons.drawableRes(provider)
    if (res != null) {
        Icon(
            painter = painterResource(id = res),
            contentDescription = null,
            tint = tint,
            modifier = modifier.size(size),
        )
    } else {
        Icon(
            imageVector = PledIcons.Cloud,
            contentDescription = null,
            tint = tint,
            modifier = modifier.size(size),
        )
    }
}
