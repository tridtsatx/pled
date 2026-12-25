package sh.pled.rc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.pled.rc.data.AppVisualSettings
import sh.pled.rc.data.HostUiState
import sh.pled.rc.data.RcStateReducers
import sh.pled.rc.data.SessionStatusUi
import sh.pled.rc.data.SessionUiState
import sh.pled.rc.data.TranscriptItemUiState
import sh.pled.rc.data.UiDensity
import sh.pled.rc.ui.components.PledBrandIcons

class UiStateHelpersTest {

    private fun session(
        id: String,
        title: String,
        updatedAtMs: Long,
        pinned: Boolean = false,
        parent: String? = null,
        branchSeq: Long? = null,
        cwd: String = "/home/dev/app",
        status: SessionStatusUi = SessionStatusUi.IDLE,
    ) = SessionUiState(
        id = id,
        name = null,
        title = title,
        cwd = cwd,
        gitBranch = "main",
        gitDirty = false,
        createdAtMs = 1L,
        updatedAtMs = updatedAtMs,
        provider = "anthropic",
        model = "claude",
        effort = "high",
        mode = "build",
        firstPrompt = "hello",
        pinned = pinned,
        parentSession = parent,
        branchedFromSeq = branchSeq,
        status = status,
    )

    private fun item(seq: Long, text: String) = TranscriptItemUiState(
        seq = seq,
        agent = "main",
        tsMs = seq * 10L,
        kind = "assistant",
        text = text,
        complete = true,
        callId = null,
        toolName = null,
        title = null,
        status = null,
        durationMs = null,
        exitCode = null,
        truncated = false,
        rawJson = "{}",
    )

    @Test
    fun sortsPinnedFirstAndTracksLineageBadge() {
        val list = RcStateReducers.sortSessions(
            listOf(
                session("a", "Older", updatedAtMs = 100),
                session("b", "Newer", updatedAtMs = 200),
                session("c", "Pinned", updatedAtMs = 50, pinned = true, parent = "abcdef123456", branchSeq = 9),
            ),
        )
        assertEquals(listOf("c", "b", "a"), list.map { it.id })
        assertEquals("Branched from abcdef12 @9", list[0].lineageLabel)
        assertNull(list[1].lineageLabel)
    }

    @Test
    fun mergesTranscriptBySequenceWithoutDuplicates() {
        val merged = RcStateReducers.mergeTranscript(
            existing = listOf(item(2, "v1"), item(1, "first")),
            incoming = listOf(item(2, "v2"), item(3, "third")),
        )
        assertEquals(listOf(1L, 2L, 3L), merged.map { it.seq })
        assertEquals("v2", merged[1].text)
    }

    @Test
    fun distinguishesLoopbackAndRelayHostsAndSelection() {
        val hosts = RcStateReducers.upsertHostSelection(
            listOf(
                HostUiState("local", "tcp://127.0.0.1:9999", "0123456789abcdef", "Pixel"),
                HostUiState("remote", "wss://relay.pled.sh", "fedcba9876543210", "Pixel"),
            ),
            activeHostName = "local",
        )
        assertTrue(hosts[0].isLoopbackTcp)
        assertEquals("Loopback TCP", hosts[0].endpointLabel)
        assertTrue(hosts[0].isActive)
        assertEquals("Relay WSS", hosts[1].endpointLabel)
        assertEquals(12, hosts[0].shortRoomId.length)
    }

    @Test
    fun visualSettingsClampStepAndResetCleanly() {
        val defaults = AppVisualSettings()
        assertTrue(defaults.isDefault)
        assertEquals(100, defaults.uiScalePercent)
        assertEquals(14, defaults.bodyFontSp)
        assertEquals(12, defaults.codeFontSp)
        assertEquals(UiDensity.DEFAULT, UiDensity.fromId("unknown"))
        assertEquals(UiDensity.COMPACT, UiDensity.fromId("compact"))

        assertEquals(AppVisualSettings.UI_SCALE_MIN, AppVisualSettings.clampUiScale(0.2f), 0.0001f)
        assertEquals(AppVisualSettings.UI_SCALE_MAX, AppVisualSettings.clampUiScale(2.5f), 0.0001f)
        assertEquals(1.05f, AppVisualSettings.stepScale(1.0f, 1, 0.8f, 1.3f), 0.0001f)
        assertEquals(0.95f, AppVisualSettings.stepScale(1.0f, -1, 0.8f, 1.3f), 0.0001f)
        assertEquals(1.30f, AppVisualSettings.stepScale(1.25f, 3, 0.8f, 1.3f), 0.0001f)
        assertEquals(false, defaults.copy(uiScale = 1.1f).isDefault)
    }

    @Test
    fun sortsActiveStatusesBeforePinnedAndIdleAndParsesWire() {
        assertEquals(SessionStatusUi.NEEDS_INPUT, SessionStatusUi.fromWire("needs_input"))
        assertEquals(SessionStatusUi.WORKING, SessionStatusUi.fromWire("working"))
        assertEquals(SessionStatusUi.DONE, SessionStatusUi.fromWire("done"))
        assertEquals(SessionStatusUi.IDLE, SessionStatusUi.fromWire("unknown"))

        val list = RcStateReducers.sortSessions(
            listOf(
                session("idle-new", "Idle new", updatedAtMs = 500),
                session("done-mid", "Done mid", updatedAtMs = 300, status = SessionStatusUi.DONE),
                session("pinned", "Pinned", updatedAtMs = 100, pinned = true),
                session("working", "Working", updatedAtMs = 50),
                session("needs", "Needs input", updatedAtMs = 10),
            ),
            statuses = mapOf(
                "working" to SessionStatusUi.WORKING,
                "needs" to SessionStatusUi.NEEDS_INPUT,
            ),
        )
        assertEquals(listOf("needs", "working", "pinned", "idle-new", "done-mid"), list.map { it.id })
        assertTrue(list[0].status.isActive)
        assertTrue(list[1].status.isActive)
        assertEquals(false, list[2].status.isActive)
    }

    @Test
    fun brandIconKeyMatchesDesktopProviderTable() {
        assertEquals("anthropic", PledBrandIcons.brandIconKey("anthropic"))
        assertEquals("claude", PledBrandIcons.brandIconKey("claude-sub"))
        assertEquals("openai", PledBrandIcons.brandIconKey("codex"))
        assertEquals("qwen", PledBrandIcons.brandIconKey("alibaba-coding-plan"))
        assertEquals("qwen", PledBrandIcons.brandIconKey("Qwen"))
        assertEquals("gemini", PledBrandIcons.brandIconKey("google"))
        assertEquals("openrouter", PledBrandIcons.brandIconKey("openrouter-eu"))
        assertNull(PledBrandIcons.brandIconKey("my-unknown-local"))
        assertNull(PledBrandIcons.brandIconKey(null))
    }

    @Test
    fun hostDisplayNamePrefersMachineNameForGenericLabels() {
        val generic = HostUiState("default", "wss://pled.sh", "abc", "A069", machineName = "svet")
        assertEquals("svet", generic.displayName)
        assertNull(generic.secondaryMachineLabel)

        val genericNumbered = HostUiState("default-2", "wss://pled.sh", "abc", "A069", machineName = "workstation")
        assertEquals("workstation", genericNumbered.displayName)
        assertNull(genericNumbered.secondaryMachineLabel)

        val custom = HostUiState("office", "wss://pled.sh", "abc", "A069", machineName = "svet")
        assertEquals("office", custom.displayName)
        assertEquals("svet", custom.secondaryMachineLabel)

        val noMachine = HostUiState("default", "wss://pled.sh", "abc", "A069", machineName = null)
        assertEquals("default", noMachine.displayName)
        assertNull(noMachine.secondaryMachineLabel)

        val conn = sh.pled.rc.data.ConnectionUiState(
            kind = sh.pled.rc.data.ConnectionBadgeKind.CONNECTED,
            hostName = "default",
            machineName = "svet",
        )
        assertEquals("svet", conn.displayHostName)
        assertEquals("Connected · svet", conn.label)
    }

    @Test
    fun reconcilesTranscriptDeltasSupersetGapsAndClears() {
        // Empty cache uses snapshot as-is.
        val empty = RcStateReducers.reconcileTranscript(
            cachedItems = emptyList(),
            cachedHasMore = false,
            snapItems = listOf(item(5, "five"), item(6, "six")),
            snapHasMore = true,
        )
        assertEquals(listOf(5L, 6L), empty.items.map { it.seq })
        assertTrue(empty.hasMoreHistory)

        // Contiguous overlapping delta merges cleanly and keeps cachedHasMore = false.
        val delta = RcStateReducers.reconcileTranscript(
            cachedItems = listOf(item(1, "one"), item(2, "two"), item(3, "old3")),
            cachedHasMore = false,
            snapItems = listOf(item(3, "new3"), item(4, "four")),
            snapHasMore = true,
        )
        assertEquals(listOf(1L, 2L, 3L, 4L), delta.items.map { it.seq })
        assertEquals("new3", delta.items[2].text)
        assertEquals(false, delta.hasMoreHistory)

        // Superset full snapshot replaces cache and uses snapshot's hasMoreHistory.
        val superset = RcStateReducers.reconcileTranscript(
            cachedItems = listOf(item(3, "three"), item(4, "four")),
            cachedHasMore = true,
            snapItems = listOf(item(1, "one"), item(2, "two"), item(3, "three"), item(4, "four")),
            snapHasMore = false,
        )
        assertEquals(listOf(1L, 2L, 3L, 4L), superset.items.map { it.seq })
        assertEquals(false, superset.hasMoreHistory)

        // Gap beyond cachedMax replaces cache instead of leaving a hole.
        val gap = RcStateReducers.reconcileTranscript(
            cachedItems = listOf(item(1, "one"), item(2, "two")),
            cachedHasMore = false,
            snapItems = listOf(item(10, "ten"), item(11, "eleven")),
            snapHasMore = true,
        )
        assertEquals(listOf(10L, 11L), gap.items.map { it.seq })
        assertTrue(gap.hasMoreHistory)

        // Empty snapshot clears transcript (/clear).
        val cleared = RcStateReducers.reconcileTranscript(
            cachedItems = listOf(item(1, "one"), item(2, "two")),
            cachedHasMore = true,
            snapItems = emptyList(),
            snapHasMore = false,
        )
        assertTrue(cleared.items.isEmpty())
        assertEquals(false, cleared.hasMoreHistory)
    }
}
