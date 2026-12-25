package sh.pled.rc.data

/**
 * Safe, pure Kotlin Markdown block and inline span parser for Compose rendering.
 * Never evaluates HTML or arbitrary links.
 */
object MarkdownParser {

    sealed class InlineSpan {
        data class Text(val value: String) : InlineSpan()
        data class Bold(val value: String) : InlineSpan()
        data class Italic(val value: String) : InlineSpan()
        data class Code(val value: String) : InlineSpan()
    }

    sealed class Block {
        data class Heading(val level: Int, val spans: List<InlineSpan>) : Block()
        data class Paragraph(val spans: List<InlineSpan>) : Block()
        data class BulletItem(val spans: List<InlineSpan>) : Block()
        data class NumberedItem(val number: String, val spans: List<InlineSpan>) : Block()
        data class Quote(val spans: List<InlineSpan>) : Block()
        data class CodeBlock(val language: String?, val code: String) : Block()
        data object Divider : Block()
    }

    fun parse(markdown: String): List<Block> {
        if (markdown.isEmpty()) return emptyList()
        val lines = markdown.replace("\r\n", "\n").replace('\r', '\n').split('\n')
        val blocks = mutableListOf<Block>()
        val paragraphBuf = mutableListOf<String>()

        fun flushParagraph() {
            if (paragraphBuf.isNotEmpty()) {
                blocks += Block.Paragraph(parseInline(paragraphBuf.joinToString("\n")))
                paragraphBuf.clear()
            }
        }

        var i = 0
        while (i < lines.size) {
            val line = lines[i]
            val trimmed = line.trimStart()

            // Fenced code block (``` or ~~~).
            val fence = when {
                trimmed.startsWith("```") -> "```"
                trimmed.startsWith("~~~") -> "~~~"
                else -> null
            }
            if (fence != null) {
                flushParagraph()
                val lang = trimmed.removePrefix(fence).trim().ifEmpty { null }
                val codeLines = mutableListOf<String>()
                i++
                while (i < lines.size && !lines[i].trimStart().startsWith(fence)) {
                    codeLines += lines[i]
                    i++
                }
                if (i < lines.size) i++ // consume closing fence
                blocks += Block.CodeBlock(language = lang, code = codeLines.joinToString("\n"))
                continue
            }

            if (trimmed.isBlank()) {
                flushParagraph()
                i++
                continue
            }

            if (isHorizontalRule(trimmed)) {
                flushParagraph()
                blocks += Block.Divider
                i++
                continue
            }

            val heading = parseHeadingLine(trimmed)
            if (heading != null) {
                flushParagraph()
                blocks += Block.Heading(level = heading.first, spans = parseInline(heading.second))
                i++
                continue
            }

            if (trimmed.startsWith("> ")) {
                flushParagraph()
                blocks += Block.Quote(parseInline(trimmed.removePrefix("> ")))
                i++
                continue
            }

            val bullet = parseBulletLine(trimmed)
            if (bullet != null) {
                flushParagraph()
                blocks += Block.BulletItem(parseInline(bullet))
                i++
                continue
            }

            val numbered = parseNumberedLine(trimmed)
            if (numbered != null) {
                flushParagraph()
                blocks += Block.NumberedItem(
                    number = numbered.first,
                    spans = parseInline(numbered.second),
                )
                i++
                continue
            }

            paragraphBuf += line
            i++
        }

        flushParagraph()
        return blocks
    }

    fun parseInline(text: String): List<InlineSpan> {
        if (text.isEmpty()) return emptyList()
        val spans = mutableListOf<InlineSpan>()
        val buf = StringBuilder()

        fun flushText() {
            if (buf.isNotEmpty()) {
                spans += InlineSpan.Text(buf.toString())
                buf.setLength(0)
            }
        }

        var i = 0
        while (i < text.length) {
            // Inline code: `...`
            if (text[i] == '`') {
                val end = text.indexOf('`', startIndex = i + 1)
                if (end > i + 1) {
                    flushText()
                    spans += InlineSpan.Code(text.substring(i + 1, end))
                    i = end + 1
                    continue
                }
            }

            // Bold: **...** or __...__
            if (i + 1 < text.length && ((text[i] == '*' && text[i + 1] == '*') || (text[i] == '_' && text[i + 1] == '_'))) {
                val marker = text.substring(i, i + 2)
                val end = text.indexOf(marker, startIndex = i + 2)
                if (end > i + 2) {
                    flushText()
                    spans += InlineSpan.Bold(text.substring(i + 2, end))
                    i = end + 2
                    continue
                }
            }

            // Italic: *...* or _..._ (avoid matching snake_case mid-word)
            val ch = text[i]
            val validItalicStart = ch == '*' ||
                (ch == '_' && (i == 0 || !text[i - 1].isLetterOrDigit()))
            if (validItalicStart) {
                val end = text.indexOf(ch, startIndex = i + 1)
                val validEnd = end > i + 1 &&
                    (ch == '*' || end + 1 >= text.length || !text[end + 1].isLetterOrDigit())
                if (validEnd) {
                    flushText()
                    spans += InlineSpan.Italic(text.substring(i + 1, end))
                    i = end + 1
                    continue
                }
            }

            buf.append(ch)
            i++
        }

        flushText()
        return spans
    }

    private fun isHorizontalRule(trimmed: String): Boolean {
        var count = 0
        var ruleChar = '\u0000'
        for (i in trimmed.indices) {
            val ch = trimmed[i]
            if (ch == ' ') continue
            if (ruleChar == '\u0000') {
                if (ch != '-' && ch != '*' && ch != '_') return false
                ruleChar = ch
            } else if (ch != ruleChar) {
                return false
            }
            count++
        }
        return count >= 3
    }

    private fun parseHeadingLine(trimmed: String): Pair<Int, String>? {
        var hashes = 0
        while (hashes < trimmed.length && hashes < 6 && trimmed[hashes] == '#') {
            hashes++
        }
        if (hashes == 0 || hashes >= trimmed.length) return null
        var ws = hashes
        while (ws < trimmed.length && trimmed[ws].isWhitespace()) {
            ws++
        }
        if (ws == hashes) return null
        return hashes to trimmed.substring(ws)
    }

    private fun parseBulletLine(trimmed: String): String? {
        if (trimmed.length < 2) return null
        val first = trimmed[0]
        if (first != '-' && first != '*' && first != '+') return null
        var ws = 1
        while (ws < trimmed.length && trimmed[ws].isWhitespace()) {
            ws++
        }
        if (ws == 1) return null
        return trimmed.substring(ws)
    }

    private fun parseNumberedLine(trimmed: String): Pair<String, String>? {
        var digits = 0
        while (digits < trimmed.length && trimmed[digits] in '0'..'9') {
            digits++
        }
        if (digits == 0 || digits + 1 >= trimmed.length || trimmed[digits] != '.') return null
        var ws = digits + 1
        while (ws < trimmed.length && trimmed[ws].isWhitespace()) {
            ws++
        }
        if (ws == digits + 1) return null
        return trimmed.substring(0, digits + 1) to trimmed.substring(ws)
    }
}
