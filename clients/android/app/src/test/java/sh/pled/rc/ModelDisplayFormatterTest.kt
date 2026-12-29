package sh.pled.rc

import org.junit.Assert.assertEquals
import org.junit.Test
import sh.pled.rc.data.ModelDisplayFormatter
import sh.pled.rc.data.ModelUiState

class ModelDisplayFormatterTest {

    private fun model(
        provider: String,
        id: String,
        displayName: String,
    ) = ModelUiState(
        provider = provider,
        model = id,
        displayName = displayName,
        contextWindow = 200_000,
        supportsImages = true,
        supportsReasoning = true,
        supportedEfforts = listOf("low", "medium", "high"),
        available = true,
    )

    @Test
    fun formatsClaudeOpusAcrossCatalogVariants() {
        assertEquals("Opus 5.6", ModelDisplayFormatter.compactModelName("anthropic", "claude-opus-5-6"))
        assertEquals(
            "Opus 5.6",
            ModelDisplayFormatter.compactModelName(
                "anthropic",
                "claude-opus-5-6",
                listOf(model("anthropic", "claude-opus-5-6", "Claude Opus 5.6")),
            ),
        )
        assertEquals(
            "Opus 5.6",
            ModelDisplayFormatter.compactModelName(
                "openrouter",
                "anthropic/claude-opus-5-6",
                listOf(model("openrouter", "anthropic/claude-opus-5-6", "Anthropic: Claude Opus 5.6")),
            ),
        )
        assertEquals(
            "Opus 5.6",
            ModelDisplayFormatter.compactModelName(
                "anthropic",
                "claude-opus-5-6",
                listOf(model("anthropic", "claude-opus-5-6", "claude-opus-5-6")),
            ),
        )
        assertEquals("Opus 5.6", ModelDisplayFormatter.compactModelName("openrouter", "anthropic/claude-opus-5-6"))
    }

    @Test
    fun formatsClaudeFamiliesAndPreservesLegacyOrder() {
        assertEquals("Sonnet 4.5", ModelDisplayFormatter.compactModelName("anthropic", "claude-sonnet-4-5-20250929"))
        assertEquals("Haiku 4.5", ModelDisplayFormatter.compactModelName("anthropic", "claude-haiku-4-5"))
        assertEquals("Fable 5.2", ModelDisplayFormatter.compactModelName("anthropic", "claude-fable-5-2"))
        assertEquals("Claude 3.7 Sonnet", ModelDisplayFormatter.compactModelName("anthropic", "claude-3-7-sonnet"))
    }

    @Test
    fun formatsOtherVendorsAndCasing() {
        assertEquals("GPT-5.4", ModelDisplayFormatter.compactModelName("openai", "gpt-5.4"))
        assertEquals("GPT-5.4 Codex", ModelDisplayFormatter.compactModelName("openai", "gpt-5-4-codex"))
        assertEquals("GPT-4o", ModelDisplayFormatter.compactModelName("openai", "gpt-4o-2024-08-06"))
        assertEquals("o3 Mini", ModelDisplayFormatter.compactModelName("openai", "o3-mini"))
        assertEquals("Gemini 3.8 Flash", ModelDisplayFormatter.compactModelName("google", "gemini-3.8-flash"))
        assertEquals("DeepSeek V4 Pro", ModelDisplayFormatter.compactModelName("deepseek", "deepseek-v4-pro"))
        assertEquals("GLM-5.4", ModelDisplayFormatter.compactModelName("zai", "z-ai/glm-5.4"))
        assertEquals("Qwen3.8 Flash", ModelDisplayFormatter.compactModelName("qwen", "qwen3.8-flash"))
        assertEquals("MiniMax M4", ModelDisplayFormatter.compactModelName("minimax", "MiniMax-M4"))
        assertEquals("Kimi K2.7 Code", ModelDisplayFormatter.compactModelName("kimi", "kimi-k2.7-code"))
    }

    @Test
    fun preservesCustomCatalogNameAndPickerFullName() {
        val custom = model("opencode-go", "glm-5-free", "GLM-5 Free")
        assertEquals("GLM-5 Free", ModelDisplayFormatter.compactModelName("opencode-go", "glm-5-free", listOf(custom)))

        val claudeCatalog = model("anthropic", "claude-opus-5-6", "Claude Opus 5.6")
        assertEquals("Claude Opus 5.6", ModelDisplayFormatter.pickerModelName(claudeCatalog))

        val vendorPrefixed = model("openrouter", "anthropic/claude-opus-5-6", "Anthropic: Claude Opus 5.6")
        assertEquals("Claude Opus 5.6", ModelDisplayFormatter.pickerModelName(vendorPrefixed))

        val rawSlug = model("anthropic", "claude-opus-5-6", "claude-opus-5-6")
        assertEquals("Claude Opus 5.6", ModelDisplayFormatter.pickerModelName(rawSlug))
    }

    @Test
    fun handlesBlankAndNullInputs() {
        assertEquals("", ModelDisplayFormatter.compactModelName("anthropic", null))
        assertEquals("", ModelDisplayFormatter.compactModelName("anthropic", "   "))
        assertEquals("", ModelDisplayFormatter.prettifyModelId("   "))
    }
}
