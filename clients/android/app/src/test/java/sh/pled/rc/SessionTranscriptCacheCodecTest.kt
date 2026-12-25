package sh.pled.rc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.pled.rc.data.SessionStatusUi
import sh.pled.rc.data.SessionTranscriptCacheCodec
import sh.pled.rc.data.SessionTranscriptCacheCodec.CachedSessionTranscript
import sh.pled.rc.data.SessionUiState
import sh.pled.rc.data.TranscriptItemUiState

class SessionTranscriptCacheCodecTest {

    private fun sampleMeta(id: String) = SessionUiState(
        id = id,
        name = "Demo | branch\\1\nline2",
        title = "Fallback title",
        cwd = "/home/dev/project",
        gitBranch = "feat/cache",
        gitDirty = true,
        createdAtMs = 100L,
        updatedAtMs = 200L,
        provider = "openai",
        model = "gpt-5",
        effort = "high",
        mode = "build",
        firstPrompt = "ignored",
        pinned = true,
        parentSession = "parent-123",
        branchedFromSeq = 42L,
        status = SessionStatusUi.WORKING,
    )

    private fun sampleItem(seq: Long, text: String, kind: String = "assistant") = TranscriptItemUiState(
        seq = seq,
        agent = "main",
        tsMs = seq * 100L,
        kind = kind,
        text = text,
        complete = true,
        callId = if (kind == "tool_call") "call_$seq" else null,
        toolName = if (kind == "tool_call") "bash" else null,
        title = if (kind == "tool_call") "ls | head\\n" else null,
        status = if (kind == "tool_call") "ok" else null,
        durationMs = if (kind == "tool_call") 123L else null,
        exitCode = if (kind == "bash_command") 0 else null,
        truncated = false,
        rawJson = "{\"huge\":\"ignored\"}",
    )

    @Test
    fun roundTripsMetaAndSpecialCharactersWithoutRawJson() {
        val entry = CachedSessionTranscript(
            sessionId = "ses_1",
            hostName = "svet",
            savedAtMs = 12345L,
            hasMoreHistory = true,
            meta = sampleMeta("ses_1"),
            items = listOf(
                sampleItem(2, "second | line\nwith \\0 sentinel", kind = "tool_call"),
                sampleItem(1, "first\tmessage", kind = "user"),
            ),
        )
        val encoded = SessionTranscriptCacheCodec.encode(entry)
        val decoded = SessionTranscriptCacheCodec.decode(encoded)
        assertNotNull(decoded)
        decoded!!
        assertEquals("ses_1", decoded.sessionId)
        assertEquals("svet", decoded.hostName)
        assertEquals(12345L, decoded.savedAtMs)
        assertTrue(decoded.hasMoreHistory)
        assertEquals("Demo | branch\\1\nline2", decoded.meta?.name)
        assertEquals(true, decoded.meta?.gitDirty)
        assertEquals(42L, decoded.meta?.branchedFromSeq)
        assertEquals(listOf(1L, 2L), decoded.items.map { it.seq })
        assertEquals("first\tmessage", decoded.items[0].text)
        assertEquals("second | line\nwith \\0 sentinel", decoded.items[1].text)
        assertEquals("bash", decoded.items[1].toolName)
        assertEquals("ls | head\\n", decoded.items[1].title)
        assertEquals(123L, decoded.items[1].durationMs)
        assertEquals("", decoded.items[0].rawJson)
        assertNull(decoded.items[0].callId)
    }

    @Test
    fun capsToLatestItemsAndSetsHasMoreHistory() {
        val items = (1L..100L).map { sampleItem(it, "msg-$it") }
        val entry = CachedSessionTranscript(
            sessionId = "ses_big",
            hostName = "svet",
            savedAtMs = 1L,
            hasMoreHistory = false,
            meta = null,
            items = items,
        )
        val decoded = SessionTranscriptCacheCodec.decode(SessionTranscriptCacheCodec.encode(entry))!!
        assertEquals(SessionTranscriptCacheCodec.MAX_CACHED_ITEMS_PER_SESSION, decoded.items.size)
        assertEquals(21L, decoded.items.first().seq)
        assertEquals(100L, decoded.items.last().seq)
        assertTrue(decoded.hasMoreHistory)
    }

    @Test
    fun truncatesOversizedItemText() {
        val huge = "x".repeat(SessionTranscriptCacheCodec.MAX_CACHED_ITEM_TEXT_CHARS + 50)
        val entry = CachedSessionTranscript(
            sessionId = "ses_text",
            hostName = "svet",
            savedAtMs = 1L,
            hasMoreHistory = false,
            meta = null,
            items = listOf(sampleItem(1L, huge)),
        )
        val decoded = SessionTranscriptCacheCodec.decode(SessionTranscriptCacheCodec.encode(entry))!!
        assertEquals(SessionTranscriptCacheCodec.MAX_CACHED_ITEM_TEXT_CHARS, decoded.items[0].text.length)
        assertTrue(decoded.items[0].truncated)
    }

    @Test
    fun rejectsMalformedPayload() {
        assertNull(SessionTranscriptCacheCodec.decode(null))
        assertNull(SessionTranscriptCacheCodec.decode(""))
        assertNull(SessionTranscriptCacheCodec.decode("wrong-header|a|b|1|0"))
        assertNull(SessionTranscriptCacheCodec.decode("v1-transcript|host|ses|notanumber|0"))
    }
}
