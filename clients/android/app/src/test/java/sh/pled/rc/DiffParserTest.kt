package sh.pled.rc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.pled.rc.data.DiffParser

class DiffParserTest {

    @Test
    fun detectsAndClassifiesUnifiedDiffLines() {
        val patch = """
            diff --git a/a.kt b/a.kt
            --- a/a.kt
            +++ b/a.kt
            @@ -1,2 +1,2 @@
             unchanged
            -old line
            +new line
        """.trimIndent()

        assertTrue(DiffParser.looksLikeDiff(null, patch))
        assertTrue(DiffParser.looksLikeDiff("diff", "plain"))
        assertFalse(DiffParser.looksLikeDiff("kotlin", "val x = 1 + 2"))

        val lines = DiffParser.parse(patch)
        assertEquals(DiffParser.LineKind.FILE_HEADER, lines[0].kind)
        assertEquals(DiffParser.LineKind.FILE_HEADER, lines[1].kind)
        assertEquals(DiffParser.LineKind.FILE_HEADER, lines[2].kind)
        assertEquals(DiffParser.LineKind.HUNK_HEADER, lines[3].kind)
        assertEquals(DiffParser.LineKind.CONTEXT, lines[4].kind)
        assertEquals(DiffParser.LineKind.REMOVED, lines[5].kind)
        assertEquals(DiffParser.LineKind.ADDED, lines[6].kind)
    }
}
