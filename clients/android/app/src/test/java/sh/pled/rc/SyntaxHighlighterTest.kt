package sh.pled.rc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.pled.rc.data.SyntaxHighlighter
import sh.pled.rc.data.SyntaxHighlighter.Lang
import sh.pled.rc.data.SyntaxHighlighter.TokenKind

class SyntaxHighlighterTest {
    private fun findKind(line: List<SyntaxHighlighter.Token>, text: String): TokenKind? =
        line.firstOrNull { it.text == text }?.kind

    @Test
    fun detectsLanguagesAndAutoDetectsJson() {
        assertEquals(Lang.JSON, SyntaxHighlighter.detectLang("json"))
        assertEquals(Lang.RUST, SyntaxHighlighter.detectLang("src/main.rs"))
        assertEquals(Lang.HTTP, SyntaxHighlighter.detectLang("http"))
        assertEquals(Lang.JSON, SyntaxHighlighter.detectLang("", """{"a": 1}"""))
        assertNull(SyntaxHighlighter.detectLang("", "plain prose"))
    }

    @Test
    fun highlightsJsonKeysValuesNumbersAndKeywords() {
        val line = SyntaxHighlighter.tokenize("""{"name": "pled", "count": 42, "ok": true, "err": null}""", "json").first()
        assertEquals(TokenKind.PROPERTY, findKind(line, "\"name\""))
        assertEquals(TokenKind.STRING, findKind(line, "\"pled\""))
        assertEquals(TokenKind.NUMBER, findKind(line, "42"))
        assertEquals(TokenKind.KEYWORD, findKind(line, "true"))
        assertEquals(TokenKind.KEYWORD, findKind(line, "null"))
    }

    @Test
    fun handlesMarkdownFencedHttpAndIgnoresMidwordUnderscores() {
        val lines = SyntaxHighlighter.tokenize(
            "```http\nPOST /api/v1/album/official/{album_id}/fetch?quality=320\n```",
            "markdown",
        )
        assertEquals(TokenKind.OPERATOR, findKind(lines[0], "```"))
        assertEquals(TokenKind.TYPE, findKind(lines[0], "http"))
        assertEquals(TokenKind.KEYWORD, findKind(lines[1], "POST"))
        assertEquals(TokenKind.TYPE, findKind(lines[1], "{album_id}"))
        assertEquals(TokenKind.OPERATOR, findKind(lines[2], "```"))

        val prose = SyntaxHighlighter.tokenize("album_id snake_case_var", "markdown").first()
        assertTrue(prose.all { it.kind == TokenKind.PLAIN })
    }

    @Test
    fun skipsOversizedLines() {
        val huge = "{\"a\": \"${"x".repeat(2500)}\"}"
        val line = SyntaxHighlighter.tokenize(huge, "json").first()
        assertEquals(listOf(SyntaxHighlighter.Token(TokenKind.PLAIN, huge)), line)
    }
}
