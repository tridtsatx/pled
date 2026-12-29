package sh.pled.rc.data

/**
 * Pure-Kotlin formatter turning raw provider/model IDs and catalog display names
 * into crisp, desktop-matching labels (e.g. `claude-opus-5-6` -> `"Opus 5.6"` in
 * compact rows/chips, `"Claude Opus 5.6"` in pickers).
 */
object ModelDisplayFormatter {
    private val CLAUDE_FAMILIES = setOf("opus", "sonnet", "haiku", "fable")

    private val SPECIAL_CASE_TOKENS = mapOf(
        "gpt" to "GPT",
        "glm" to "GLM",
        "oss" to "OSS",
        "swe" to "SWE",
        "ai" to "AI",
        "deepseek" to "DeepSeek",
        "minimax" to "MiniMax",
        "openai" to "OpenAI",
        "xai" to "xAI",
        "chatgpt" to "ChatGPT",
        "o1" to "o1",
        "o3" to "o3",
        "o4" to "o4",
    )

    private val HYPHEN_JOIN_PREFIXES = setOf("GPT", "GLM")

    fun compactModelName(
        provider: String?,
        model: String?,
        models: List<ModelUiState> = emptyList(),
    ): String {
        val rawModel = model?.trim().orEmpty()
        if (rawModel.isEmpty()) return ""
        val matched = models.firstOrNull { it.provider == provider && it.model == rawModel }
            ?: models.firstOrNull { it.model == rawModel }
        val base = resolveDisplayName(matched?.displayName, rawModel)
        return shortenForCompact(base)
    }

    fun pickerModelName(model: ModelUiState): String =
        resolveDisplayName(model.displayName, model.model)

    fun prettifyModelId(raw: String): String {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return ""
        val withoutTag = stripLeadingBracketTag(trimmed)
        val withoutVendor = stripVendorColonPrefix(withoutTag)
        val base = withoutVendor.substringAfterLast('/')
        val parts = base.split('-', '_', ':').filter { it.isNotEmpty() }.toMutableList()
        if (parts.isEmpty()) return ""
        stripSnapshotDate(parts)

        val words = ArrayList<String>(parts.size)
        var afterVersion = false
        for (part in parts) {
            val isVersion = isVersionPart(part)
            val formatted = formatToken(part)
            if (words.isNotEmpty()) {
                val lastIdx = words.lastIndex
                val last = words[lastIdx]
                if (isVersion && afterVersion) {
                    words[lastIdx] = "$last.$part"
                } else if (last in HYPHEN_JOIN_PREFIXES && part[0] in '0'..'9') {
                    words[lastIdx] = "$last-$part"
                } else {
                    words += formatted
                }
            } else {
                words += formatted
            }
            afterVersion = isVersion
        }
        return words.joinToString(" ")
    }

    private fun resolveDisplayName(displayName: String?, rawModel: String): String {
        val trimmedModel = rawModel.trim()
        val cleaned = stripVendorColonPrefix(displayName?.trim().orEmpty())
        val trustDisplay = cleaned.isNotEmpty() &&
            !cleaned.equals(trimmedModel, ignoreCase = true) &&
            !cleaned.contains('/') &&
            !looksLikeRawSlug(cleaned)
        return if (trustDisplay) {
            cleaned
        } else {
            prettifyModelId(cleaned.ifEmpty { trimmedModel })
        }
    }

    private fun shortenForCompact(base: String): String {
        if (!base.startsWith("Claude ", ignoreCase = true)) return base
        val rest = base.substring(7).trim()
        if (rest.isEmpty()) return base
        val firstWordEnd = rest.indexOfFirst { it == ' ' || it == '-' || it == '(' }
        val firstWord = if (firstWordEnd >= 0) rest.substring(0, firstWordEnd) else rest
        return if (firstWord.lowercase() in CLAUDE_FAMILIES) rest else base
    }

    private fun stripLeadingBracketTag(value: String): String {
        if (!value.startsWith('[')) return value
        val closeIdx = value.indexOf(']')
        if (closeIdx <= 0 || closeIdx + 1 >= value.length) return value
        val after = value.substring(closeIdx + 1)
        return if (after[0].isWhitespace()) after.trimStart() else value
    }

    private fun stripVendorColonPrefix(value: String): String {
        val sep = value.indexOf(": ")
        if (sep !in 1..24) return value
        val prefix = value.substring(0, sep)
        if (prefix.any { it in '0'..'9' }) return value
        val remainder = value.substring(sep + 2).trim()
        return remainder.ifEmpty { value }
    }

    private fun looksLikeRawSlug(s: String): Boolean {
        if (s.contains(' ')) return false
        if (s.none { it == '-' || it == '_' || it == ':' }) return false
        var hasLetter = false
        for (ch in s) {
            if (ch.isLetter()) {
                hasLetter = true
                if (!ch.isLowerCase()) return false
            }
        }
        return hasLetter
    }

    private fun formatToken(part: String): String {
        SPECIAL_CASE_TOKENS[part.lowercase()]?.let { return it }
        if (part.isEmpty()) return part
        if (part[0] in 'A'..'Z' || part.drop(1).any { it in 'A'..'Z' }) return part
        val first = part[0]
        return if (first in 'a'..'z') {
            first.uppercaseChar() + part.substring(1)
        } else {
            part
        }
    }

    private fun isVersionPart(part: String): Boolean =
        part.length in 1..2 && part.all { it in '0'..'9' }

    private fun stripSnapshotDate(parts: MutableList<String>) {
        fun isDigits(token: String, minLen: Int, maxLen: Int): Boolean =
            token.length in minLen..maxLen && token.all { it in '0'..'9' }

        val n = parts.size
        if (
            n > 3 &&
            isDigits(parts[n - 3], 4, 4) &&
            isDigits(parts[n - 2], 2, 2) &&
            isDigits(parts[n - 1], 2, 2)
        ) {
            parts.subList(n - 3, n).clear()
        } else if (n > 1 && isDigits(parts[n - 1], 6, Int.MAX_VALUE)) {
            parts.removeAt(n - 1)
        }
    }
}
