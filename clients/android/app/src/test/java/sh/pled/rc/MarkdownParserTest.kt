package sh.pled.rc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.pled.rc.data.MarkdownParser

class MarkdownParserTest {

    @Test
    fun parsesHeadingsListsQuotesDividerAndFencedCode() {
        val md = """
            # Title
            Intro paragraph with **bold**, *italic*, and `code`.

            - First item
            - Second item
            1. Step one
            > Quote line
            ---
            ```kotlin
            val x = 1
            ```
        """.trimIndent()

        val blocks = MarkdownParser.parse(md)
        assertTrue(blocks[0] is MarkdownParser.Block.Heading)
        assertEquals(1, (blocks[0] as MarkdownParser.Block.Heading).level)
        assertTrue(blocks[1] is MarkdownParser.Block.Paragraph)
        val spans = (blocks[1] as MarkdownParser.Block.Paragraph).spans
        assertTrue(spans.any { it == MarkdownParser.InlineSpan.Bold("bold") })
        assertTrue(spans.any { it == MarkdownParser.InlineSpan.Italic("italic") })
        assertTrue(spans.any { it == MarkdownParser.InlineSpan.Code("code") })
        assertTrue(blocks[2] is MarkdownParser.Block.BulletItem)
        assertTrue(blocks[3] is MarkdownParser.Block.BulletItem)
        assertTrue(blocks[4] is MarkdownParser.Block.NumberedItem)
        assertTrue(blocks[5] is MarkdownParser.Block.Quote)
        assertEquals(MarkdownParser.Block.Divider, blocks[6])
        val code = blocks[7] as MarkdownParser.Block.CodeBlock
        assertEquals("kotlin", code.language)
        assertEquals("val x = 1", code.code)
    }

    @Test
    fun preservesSnakeCaseWithoutItalicizingAndHandlesUnclosedFence() {
        val spans = MarkdownParser.parseInline("use my_var_name here")
        assertEquals(listOf(MarkdownParser.InlineSpan.Text("use my_var_name here")), spans)

        val blocks = MarkdownParser.parse("```rust\nfn main() {}")
        assertEquals(1, blocks.size)
        val code = blocks[0] as MarkdownParser.Block.CodeBlock
        assertEquals("rust", code.language)
        assertEquals("fn main() {}", code.code)
    }
}
