package sh.pled.rc.data

import androidx.compose.runtime.Immutable
import uniffi.pled_harness_remote_ffi.RcAuthInfo
import uniffi.pled_harness_remote_ffi.RcConnectionState
import uniffi.pled_harness_remote_ffi.RcHostInfo
import uniffi.pled_harness_remote_ffi.RcModelInfo
import uniffi.pled_harness_remote_ffi.RcPermissionRequest
import uniffi.pled_harness_remote_ffi.RcQuestionOption
import uniffi.pled_harness_remote_ffi.RcQuestionRequest
import uniffi.pled_harness_remote_ffi.RcSessionMeta
import uniffi.pled_harness_remote_ffi.RcTaskInfo
import uniffi.pled_harness_remote_ffi.RcTranscriptItem

enum class ConnectionBadgeKind {
    CONNECTED,
    CONNECTING,
    RECONNECTING,
    DISCONNECTED,
}

@Immutable
data class HostUiState(
    val name: String,
    val relayUrl: String,
    val roomId: String,
    val deviceName: String,
    val isActive: Boolean = false,
    val machineName: String? = null,
) {
    val displayName: String
        get() {
            val cleanedMachine = machineName?.trim()?.takeIf { it.isNotEmpty() }
            return if (cleanedMachine != null && isGenericHostLabel(name)) {
                cleanedMachine
            } else {
                name
            }
        }
    val secondaryMachineLabel: String?
        get() {
            val cleanedMachine = machineName?.trim()?.takeIf { it.isNotEmpty() } ?: return null
            return if (cleanedMachine == displayName) null else cleanedMachine
        }
    val isLoopbackTcp: Boolean get() = relayUrl.startsWith("tcp://")
    val endpointLabel: String
        get() = when {
            relayUrl.startsWith("tcp://") -> "Loopback TCP"
            relayUrl.startsWith("ws://") -> "Loopback WS"
            else -> "Relay WSS"
        }
    val shortRoomId: String get() = roomId.take(12)

    companion object {
        fun isGenericHostLabel(label: String): Boolean {
            val lower = label.trim().lowercase()
            return lower == "default" || lower.startsWith("default-")
        }
    }
}

enum class SessionStatusUi(
    val wire: String,
    val sortPriority: Int,
) {
    NEEDS_INPUT("needs_input", 2),
    WORKING("working", 1),
    DONE("done", 0),
    IDLE("idle", 0),
    ;

    val isActive: Boolean get() = this == WORKING || this == NEEDS_INPUT

    companion object {
        fun fromWire(raw: String?): SessionStatusUi = when (raw?.trim()?.lowercase()) {
            "needs_input" -> NEEDS_INPUT
            "working" -> WORKING
            "done" -> DONE
            else -> IDLE
        }
    }
}

@Immutable
data class SessionUiState(
    val id: String,
    val name: String?,
    val title: String,
    val cwd: String,
    val gitBranch: String?,
    val gitDirty: Boolean?,
    val createdAtMs: Long,
    val updatedAtMs: Long,
    val provider: String,
    val model: String,
    val effort: String,
    val mode: String,
    val firstPrompt: String?,
    val pinned: Boolean,
    val parentSession: String?,
    val branchedFromSeq: Long?,
    val status: SessionStatusUi = SessionStatusUi.IDLE,
) {
    val displayTitle: String get() = name?.takeIf { it.isNotBlank() } ?: title.ifBlank { "Untitled session" }
    val hasLineage: Boolean get() = !parentSession.isNullOrBlank()
    val lineageLabel: String?
        get() = if (hasLineage) {
            val seqPart = branchedFromSeq?.let { " @$it" } ?: ""
            "Branched from ${parentSession!!.take(8)}$seqPart"
        } else {
            null
        }
    val cwdBasename: String
        get() = cwd.trimEnd('/').substringAfterLast('/').ifBlank { cwd }
}

@Immutable
data class TranscriptItemUiState(
    val seq: Long,
    val agent: String,
    val tsMs: Long,
    val kind: String,
    val text: String,
    val complete: Boolean,
    val callId: String?,
    val toolName: String?,
    val title: String?,
    val status: String?,
    val durationMs: Long?,
    val exitCode: Int?,
    val truncated: Boolean,
    val rawJson: String,
) {
    val isUser: Boolean get() = kind == "user"
    val isAssistant: Boolean get() = kind == "assistant"
    val isReasoning: Boolean get() = kind == "reasoning"
    val isToolCall: Boolean get() = kind == "tool_call"
    val isBashCommand: Boolean get() = kind == "bash_command"
    val isCollapsible: Boolean get() = isReasoning || isToolCall || isBashCommand
}

@Immutable
data class PermissionUiState(
    val id: String,
    val agent: String,
    val agentName: String,
    val callId: String,
    val tool: String,
    val title: String,
    val detail: String,
    val risk: String?,
    val createdAtMs: Long,
    val projectRule: String?,
)

@Immutable
data class QuestionOptionUiState(
    val label: String,
    val description: String,
    val recommended: Boolean,
)

@Immutable
data class QuestionUiState(
    val id: String,
    val agent: String,
    val agentName: String,
    val callId: String,
    val header: String,
    val question: String,
    val options: List<QuestionOptionUiState>,
    val multiSelect: Boolean,
    val createdAtMs: Long,
)

@Immutable
data class TaskUiState(
    val id: String,
    val session: String,
    val owner: String,
    val label: String,
    val command: String,
    val cwd: String,
    val status: String,
    val backgrounded: Boolean,
    val exitCode: Int?,
    val startedAtMs: Long,
    val endedAtMs: Long?,
    val percent: Float?,
    val progressMessage: String?,
    val warnings: Int,
    val errors: Int,
    val outputBytes: Long,
    val acked: Boolean,
    val timedOut: Boolean,
) {
    val isRunning: Boolean get() = status == "running"
    val isSubagent: Boolean get() = owner.isNotBlank() && owner != "main"
}

@Immutable
data class ModelUiState(
    val provider: String,
    val model: String,
    val displayName: String,
    val contextWindow: Int,
    val supportsImages: Boolean,
    val supportsReasoning: Boolean,
    val supportedEfforts: List<String>,
    val available: Boolean,
)

@Immutable
data class AuthUiState(
    val id: String,
    val displayName: String,
    val authKind: String,
    val detail: String,
    val recommended: Boolean,
    val state: String,
    val reason: String?,
    val accounts: List<String>,
    val active: String?,
)

@Immutable
data class ConnectionUiState(
    val kind: ConnectionBadgeKind = ConnectionBadgeKind.DISCONNECTED,
    val hostName: String? = null,
    val machineName: String? = null,
    val daemonVersion: String? = null,
    val reconnectAttempt: Int? = null,
    val reason: String? = null,
) {
    val displayHostName: String?
        get() {
            val name = hostName ?: return null
            val cleanedMachine = machineName?.trim()?.takeIf { it.isNotEmpty() }
            return if (cleanedMachine != null && HostUiState.isGenericHostLabel(name)) {
                cleanedMachine
            } else {
                name
            }
        }

    val label: String
        get() = when (kind) {
            ConnectionBadgeKind.CONNECTED -> displayHostName?.let { "Connected · $it" } ?: "Connected"
            ConnectionBadgeKind.CONNECTING -> displayHostName?.let { "Connecting to $it…" } ?: "Connecting…"
            ConnectionBadgeKind.RECONNECTING -> "Reconnecting (${reconnectAttempt ?: 1})…"
            ConnectionBadgeKind.DISCONNECTED -> "Disconnected"
        }
}

enum class UiDensity(
    val id: String,
    val label: String,
    val spacingFactor: Float,
) {
    COMPACT("compact", "Compact", 0.78f),
    DEFAULT("default", "Default", 1.00f),
    COMFORTABLE("comfortable", "Comfortable", 1.22f),
    ;

    companion object {
        fun fromId(id: String?): UiDensity =
            entries.firstOrNull { it.id == id } ?: DEFAULT
    }
}

@Immutable
data class AppVisualSettings(
    val isDarkTheme: Boolean = true,
    val uiScale: Float = DEFAULT_SCALE,
    val fontScale: Float = DEFAULT_SCALE,
    val codeFontScale: Float = DEFAULT_SCALE,
    val density: UiDensity = UiDensity.DEFAULT,
    val showThinkingExpanded: Boolean = false,
    val wrapCodeLines: Boolean = false,
) {
    val isDefault: Boolean
        get() = this == AppVisualSettings()

    val uiScalePercent: Int
        get() = (uiScale * 100f).let { kotlin.math.round(it).toInt() }

    val bodyFontSp: Int
        get() = (14f * fontScale).let { kotlin.math.round(it).toInt() }

    val codeFontSp: Int
        get() = (12f * codeFontScale).let { kotlin.math.round(it).toInt() }

    companion object {
        const val DEFAULT_SCALE = 1.0f
        const val SCALE_STEP = 0.05f
        const val UI_SCALE_MIN = 0.80f
        const val UI_SCALE_MAX = 1.30f
        const val FONT_SCALE_MIN = 0.80f
        const val FONT_SCALE_MAX = 1.40f
        const val CODE_FONT_SCALE_MIN = 0.80f
        const val CODE_FONT_SCALE_MAX = 1.40f

        private fun roundStep(value: Float, min: Float, max: Float): Float {
            val clamped = value.coerceIn(min, max)
            return kotlin.math.round(clamped * 20f) / 20f
        }

        fun clampUiScale(value: Float): Float = roundStep(value, UI_SCALE_MIN, UI_SCALE_MAX)
        fun clampFontScale(value: Float): Float = roundStep(value, FONT_SCALE_MIN, FONT_SCALE_MAX)
        fun clampCodeFontScale(value: Float): Float = roundStep(value, CODE_FONT_SCALE_MIN, CODE_FONT_SCALE_MAX)

        fun stepScale(current: Float, steps: Int, min: Float, max: Float): Float =
            roundStep(current + steps * SCALE_STEP, min, max)
    }
}

sealed interface AppDestination {
    data object Hosts : AppDestination
    data class Pair(val prefillCode: String? = null) : AppDestination
    data object Sessions : AppDestination
    data class Chat(val sessionId: String) : AppDestination
    data object Settings : AppDestination
}

@Immutable
data class PendingAttachmentUi(
    val name: String,
    val mime: String,
    val sizeBytes: Long,
    val uploadedHash: String? = null,
    val isUploading: Boolean = false,
)

@Immutable
data class RcUiState(
    val destination: AppDestination = AppDestination.Hosts,
    val visualSettings: AppVisualSettings = AppVisualSettings(),
    val nativeAvailable: Boolean = true,
    val nativeUnavailableReason: String? = null,
    val connection: ConnectionUiState = ConnectionUiState(),
    val hosts: List<HostUiState> = emptyList(),
    val hostsLoaded: Boolean = false,
    val activeHostName: String? = null,
    val autoConnectLastHost: Boolean = true,
    val deviceName: String = "Android",
    val sessions: List<SessionUiState> = emptyList(),
    val sessionStatuses: Map<String, SessionStatusUi> = emptyMap(),
    val openingSessionId: String? = null,
    val isSyncingSession: Boolean = false,
    val searchQuery: String = "",
    val activeSession: SessionUiState? = null,
    val transcript: List<TranscriptItemUiState> = emptyList(),
    val hasMoreHistory: Boolean = false,
    val isLoadingHistory: Boolean = false,
    val pendingPermissions: List<PermissionUiState> = emptyList(),
    val pendingQuestions: List<QuestionUiState> = emptyList(),
    val tasks: List<TaskUiState> = emptyList(),
    val models: List<ModelUiState> = emptyList(),
    val authProviders: List<AuthUiState> = emptyList(),
    val turnActive: Boolean = false,
    val isBusy: Boolean = false,
    val isRefreshingSessions: Boolean = false,
    val composerText: String = "",
    val pendingAttachments: List<PendingAttachmentUi> = emptyList(),
    val pendingDeepLink: DeepLinkParser.ParsedPairing? = null,
    val showTasksSheet: Boolean = false,
    val showSettingsSheet: Boolean = false,
    val showModelPicker: Boolean = false,
    val showModePicker: Boolean = false,
    val showEffortPicker: Boolean = false,
    val errorBanner: String? = null,
    val statusNotice: String? = null,
) {
    val isDarkTheme: Boolean
        get() = visualSettings.isDarkTheme

    val availableCwds: List<String>
        get() = sessions.map { it.cwd }.filter { it.isNotBlank() }.distinct().sorted()

    val activeHostDisplayName: String?
        get() {
            val active = activeHostName
            if (!active.isNullOrBlank()) {
                hosts.firstOrNull { it.name == active }?.let { return it.displayName }
                if (connection.hostName == active) {
                    connection.displayHostName?.let { return it }
                }
                return active
            }
            return connection.displayHostName
        }

    val runningTaskCount: Int
        get() = tasks.count { it.isRunning }
}

/** Pure helper functions for merging transcript deltas and sorting sessions. */
object RcStateReducers {
    data class ReconciledTranscript(
        val items: List<TranscriptItemUiState>,
        val hasMoreHistory: Boolean,
    )

    fun reconcileTranscript(
        cachedItems: List<TranscriptItemUiState>,
        cachedHasMore: Boolean,
        snapItems: List<TranscriptItemUiState>,
        snapHasMore: Boolean,
    ): ReconciledTranscript {
        if (cachedItems.isEmpty()) {
            return ReconciledTranscript(snapItems, snapHasMore)
        }
        if (snapItems.isEmpty()) {
            return ReconciledTranscript(emptyList(), snapHasMore)
        }
        val cachedMin = cachedItems.first().seq
        val cachedMax = cachedItems.last().seq
        val snapMin = snapItems.first().seq
        val snapMax = snapItems.last().seq
        if (snapMax < cachedMin || snapMin > cachedMax || snapMin <= cachedMin) {
            return ReconciledTranscript(snapItems, snapHasMore)
        }
        return ReconciledTranscript(
            items = mergeTranscript(cachedItems, snapItems),
            hasMoreHistory = cachedHasMore,
        )
    }
    fun mergeTranscript(
        existing: List<TranscriptItemUiState>,
        incoming: List<TranscriptItemUiState>,
    ): List<TranscriptItemUiState> {
        if (incoming.isEmpty()) return existing
        val bySeq = LinkedHashMap<Long, TranscriptItemUiState>(existing.size + incoming.size)
        for (item in existing) {
            bySeq[item.seq] = item
        }
        for (item in incoming) {
            bySeq[item.seq] = item
        }
        return bySeq.values.sortedBy { it.seq }
    }

    fun sortSessions(
        sessions: List<SessionUiState>,
        statuses: Map<String, SessionStatusUi> = emptyMap(),
    ): List<SessionUiState> =
        sessions
            .map { s ->
                val resolved = statuses[s.id] ?: s.status
                if (resolved == s.status) s else s.copy(status = resolved)
            }
            .sortedWith(
                compareByDescending<SessionUiState> { it.status.sortPriority }
                    .thenByDescending { it.pinned }
                    .thenByDescending { it.updatedAtMs },
            )

    fun upsertSession(
        existing: List<SessionUiState>,
        incoming: List<SessionUiState>,
        statuses: Map<String, SessionStatusUi> = emptyMap(),
    ): List<SessionUiState> {
        val byId = existing.associateByTo(LinkedHashMap()) { it.id }
        for (session in incoming) {
            val prevStatus = statuses[session.id] ?: byId[session.id]?.status
            val nextStatus = if (session.status.isActive) {
                session.status
            } else {
                prevStatus ?: session.status
            }
            byId[session.id] = session.copy(status = nextStatus)
        }
        return sortSessions(byId.values.toList(), statuses)
    }

    fun upsertTask(
        existing: List<TaskUiState>,
        task: TaskUiState,
    ): List<TaskUiState> {
        val byId = existing.associateByTo(LinkedHashMap()) { it.id }
        byId[task.id] = task
        return byId.values.sortedWith(
            compareByDescending<TaskUiState> { it.isRunning }
                .thenByDescending { it.startedAtMs },
        )
    }

    fun upsertHostSelection(
        hosts: List<HostUiState>,
        activeHostName: String?,
    ): List<HostUiState> = hosts.map { it.copy(isActive = it.name == activeHostName) }

    fun filterSessions(
        sessions: List<SessionUiState>,
        query: String,
    ): List<SessionUiState> {
        val q = query.trim().lowercase()
        if (q.isEmpty()) return sessions
        return sessions.filter { s ->
            s.displayTitle.lowercase().contains(q) ||
                s.cwd.lowercase().contains(q) ||
                (s.gitBranch?.lowercase()?.contains(q) == true) ||
                (s.firstPrompt?.lowercase()?.contains(q) == true)
        }
    }
}

fun RcHostInfo.toUi(activeHostName: String?): HostUiState = HostUiState(
    name = name,
    relayUrl = relayUrl,
    roomId = roomId,
    deviceName = deviceName,
    isActive = name == activeHostName,
    machineName = machineName,
)

fun RcSessionMeta.toUi(): SessionUiState = SessionUiState(
    id = id,
    name = name,
    title = title,
    cwd = cwd,
    gitBranch = gitBranch,
    gitDirty = gitDirty,
    createdAtMs = createdAtMs.toLong(),
    updatedAtMs = updatedAtMs.toLong(),
    provider = provider,
    model = model,
    effort = effort,
    mode = mode,
    firstPrompt = firstPrompt,
    pinned = pinned,
    parentSession = parentSession,
    branchedFromSeq = branchedFromSeq?.toLong(),
    status = SessionStatusUi.fromWire(status),
)

fun RcTranscriptItem.toUi(): TranscriptItemUiState = TranscriptItemUiState(
    seq = seq.toLong(),
    agent = agent,
    tsMs = tsMs.toLong(),
    kind = kind,
    text = text,
    complete = complete,
    callId = callId,
    toolName = toolName,
    title = title,
    status = status,
    durationMs = durationMs?.toLong(),
    exitCode = exitCode,
    truncated = truncated,
    rawJson = json,
)

fun RcPermissionRequest.toUi(): PermissionUiState = PermissionUiState(
    id = id,
    agent = agent,
    agentName = agentName,
    callId = callId,
    tool = tool,
    title = title,
    detail = detail,
    risk = risk,
    createdAtMs = createdAtMs.toLong(),
    projectRule = projectRule,
)

fun RcQuestionOption.toUi(): QuestionOptionUiState = QuestionOptionUiState(
    label = label,
    description = description,
    recommended = recommended,
)

fun RcQuestionRequest.toUi(): QuestionUiState = QuestionUiState(
    id = id,
    agent = agent,
    agentName = agentName,
    callId = callId,
    header = header,
    question = question,
    options = options.map { it.toUi() },
    multiSelect = multiSelect,
    createdAtMs = createdAtMs.toLong(),
)

fun RcTaskInfo.toUi(): TaskUiState = TaskUiState(
    id = id,
    session = session,
    owner = owner,
    label = label,
    command = command,
    cwd = cwd,
    status = status,
    backgrounded = backgrounded,
    exitCode = exitCode,
    startedAtMs = startedAtMs.toLong(),
    endedAtMs = endedAtMs?.toLong(),
    percent = percent,
    progressMessage = progressMessage,
    warnings = warnings.toInt(),
    errors = errors.toInt(),
    outputBytes = outputBytes.toLong(),
    acked = acked,
    timedOut = timedOut,
)

fun RcModelInfo.toUi(): ModelUiState = ModelUiState(
    provider = provider,
    model = model,
    displayName = displayName,
    contextWindow = contextWindow.toInt(),
    supportsImages = supportsImages,
    supportsReasoning = supportsReasoning,
    supportedEfforts = supportedEfforts,
    available = available,
)

fun RcAuthInfo.toUi(): AuthUiState = AuthUiState(
    id = id,
    displayName = displayName,
    authKind = authKind,
    detail = detail,
    recommended = recommended,
    state = state,
    reason = reason,
    accounts = accounts,
    active = active,
)

fun RcConnectionState.toUi(): ConnectionUiState = when (this) {
    is RcConnectionState.Disconnected -> ConnectionUiState(
        kind = ConnectionBadgeKind.DISCONNECTED,
        reason = reason,
    )
    is RcConnectionState.Connecting -> ConnectionUiState(
        kind = ConnectionBadgeKind.CONNECTING,
        hostName = hostName,
    )
    is RcConnectionState.Connected -> ConnectionUiState(
        kind = ConnectionBadgeKind.CONNECTED,
        hostName = hostName,
        machineName = machineName,
        daemonVersion = daemonVersion,
    )
    is RcConnectionState.Reconnecting -> ConnectionUiState(
        kind = ConnectionBadgeKind.RECONNECTING,
        hostName = hostName,
        reconnectAttempt = attempt.toInt(),
    )
}
