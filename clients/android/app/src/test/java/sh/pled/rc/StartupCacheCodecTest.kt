package sh.pled.rc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.pled.rc.data.HostUiState
import sh.pled.rc.data.SessionStatusUi
import sh.pled.rc.data.SessionUiState
import sh.pled.rc.data.StartupCacheCodec

class StartupCacheCodecTest {

    @Test
    fun roundTripsHostsIncludingSpecialCharacters() {
        val hosts = listOf(
            HostUiState(
                name = "work|box\\1",
                relayUrl = "wss://pled.sh/v1/relay",
                roomId = "room\nid\t123",
                deviceName = "A069\r\nPhone",
                isActive = true,
                machineName = "svet|box",
            ),
            HostUiState(
                name = "loopback",
                relayUrl = "tcp://127.0.0.1:9123",
                roomId = "abcdef",
                deviceName = "Pixel",
                isActive = false,
                machineName = null,
            ),
        )
        val encoded = StartupCacheCodec.encodeHosts(hosts)
        assertTrue(encoded.startsWith("v2-hosts\n"))
        val decoded = StartupCacheCodec.decodeHosts(encoded)
        assertEquals(2, decoded.size)
        assertEquals("work|box\\1", decoded[0].name)
        assertEquals("wss://pled.sh/v1/relay", decoded[0].relayUrl)
        assertEquals("room\nid\t123", decoded[0].roomId)
        assertEquals("A069\r\nPhone", decoded[0].deviceName)
        assertEquals("svet|box", decoded[0].machineName)
        assertEquals(false, decoded[0].isActive)
        assertEquals("loopback", decoded[1].name)
        assertNull(decoded[1].machineName)
    }

    @Test
    fun decodesLegacyV1HostsWithNullMachineName() {
        val v1 = "v1-hosts\ndefault|wss://pled.sh/v1/relay|room123|A069"
        val decoded = StartupCacheCodec.decodeHosts(v1)
        assertEquals(1, decoded.size)
        assertEquals("default", decoded[0].name)
        assertNull(decoded[0].machineName)
    }

    @Test
    fun roundTripsSessionsResetsStatusAndCapsAtSixty() {
        val sessions = (0 until 75).map { idx ->
            SessionUiState(
                id = "sess-$idx",
                name = if (idx % 2 == 0) "Custom|$idx\nname" else null,
                title = "Title\\$idx",
                cwd = "/home/user/proj_$idx",
                gitBranch = if (idx % 3 == 0) "feat/a|b" else null,
                gitDirty = when (idx % 3) {
                    0 -> true
                    1 -> false
                    else -> null
                },
                createdAtMs = 1000L + idx,
                updatedAtMs = 2000L + idx,
                provider = "anthropic",
                model = "claude",
                effort = "high",
                mode = "bypass",
                firstPrompt = "should not be cached",
                pinned = idx == 0,
                parentSession = if (idx == 0) "parent-1" else null,
                branchedFromSeq = if (idx == 0) 42L else null,
                status = SessionStatusUi.WORKING,
            )
        }
        val encoded = StartupCacheCodec.encodeSessions(sessions)
        val decoded = StartupCacheCodec.decodeSessions(encoded)
        assertEquals(StartupCacheCodec.MAX_CACHED_SESSIONS, decoded.size)
        assertEquals("Custom|0\nname", decoded[0].name)
        assertEquals("Title\\0", decoded[0].title)
        assertEquals("feat/a|b", decoded[0].gitBranch)
        assertEquals(true, decoded[0].gitDirty)
        assertEquals(true, decoded[0].pinned)
        assertEquals("parent-1", decoded[0].parentSession)
        assertEquals(42L, decoded[0].branchedFromSeq)
        assertNull(decoded[0].firstPrompt)
        assertEquals(SessionStatusUi.IDLE, decoded[0].status)
        assertNull(decoded[1].name)
        assertEquals(false, decoded[1].gitDirty)
        assertNull(decoded[2].gitDirty)
        assertEquals(SessionStatusUi.IDLE, decoded[1].status)
    }

    @Test
    fun returnsEmptyListOnCorruptOrUnknownPayloads() {
        assertTrue(StartupCacheCodec.decodeHosts(null).isEmpty())
        assertTrue(StartupCacheCodec.decodeHosts("").isEmpty())
        assertTrue(StartupCacheCodec.decodeHosts("v99-hosts\nbad").isEmpty())
        assertTrue(StartupCacheCodec.decodeHosts("v1-hosts\nonly|two").isEmpty())
        assertTrue(StartupCacheCodec.decodeHosts("v2-hosts\na|b|c|d").isEmpty())
        assertTrue(StartupCacheCodec.decodeSessions(null).isEmpty())
        assertTrue(StartupCacheCodec.decodeSessions("bad-header\nx|y").isEmpty())
        assertTrue(StartupCacheCodec.decodeSessions("v1-sessions\n1|2|3").isEmpty())
        assertTrue(
            StartupCacheCodec.decodeSessions(
                "v1-sessions\nid|name|title|cwd|br|2|1|2|p|m|e|mode|0|par|",
            ).isEmpty(),
        )
    }
}
