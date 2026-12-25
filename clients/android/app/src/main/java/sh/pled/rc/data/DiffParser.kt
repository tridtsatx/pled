package sh.pled.rc.data

/**
 * Pure Kotlin helper for recognizing and classifying unified diff lines for subtle tinting.
 */
object DiffParser {

    enum class LineKind {
        FILE_HEADER,
        HUNK_HEADER,
        ADDED,
        REMOVED,
        CONTEXT,
    }

    data class DiffLine(
        val text: String,
        val kind: LineKind,
    )

    fun looksLikeDiff(language: String?, text: String): Boolean {
        if (language.equals("diff", ignoreCase = true) || language.equals("patch", ignoreCase = true)) {
            return true
        }
        var hasHunk = false
        var hasAdd = false
        var hasRemove = false
        var count = 0
        for (line in text.lineSequence()) {
            if (line.startsWith("diff --git ")) return true
            if (line.startsWith("@@ ")) return true
            if (line.startsWith("+") && !line.startsWith("+++")) hasAdd = true
            if (line.startsWith("-") && !line.startsWith("---")) hasRemove = true
            if (hasAdd && hasRemove) return true
            if (++count >= 120) break
        }
        return hasHunk || (hasAdd && hasRemove)
    }

    fun parse(text: String): List<DiffLine> {
        if (text.isEmpty()) return emptyList()
        return text.replace("\r\n", "\n").replace('\r', '\n').split('\n').map { line ->
            DiffLine(text = line, kind = classifyLine(line))
        }
    }

    fun classifyLine(line: String): LineKind = when {
        line.startsWith("diff --git ") ||
            line.startsWith("index ") ||
            line.startsWith("--- ") ||
            line.startsWith("+++ ") -> LineKind.FILE_HEADER
        line.startsWith("@@") -> LineKind.HUNK_HEADER
        line.startsWith("+") -> LineKind.ADDED
        line.startsWith("-") -> LineKind.REMOVED
        else -> LineKind.CONTEXT
    }
}
