package sh.pled.rc.data

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext
import sh.pled.rc.security.KeyVaultImpl
import uniffi.pled_harness_remote_ffi.RcAttachment
import uniffi.pled_harness_remote_ffi.RcAuthInfo
import uniffi.pled_harness_remote_ffi.RcConnectionState
import uniffi.pled_harness_remote_ffi.RcEventListener
import uniffi.pled_harness_remote_ffi.RcModelInfo
import uniffi.pled_harness_remote_ffi.RcPermissionDecision
import uniffi.pled_harness_remote_ffi.RcPermissionRequest
import uniffi.pled_harness_remote_ffi.RcQuestionAnswer
import uniffi.pled_harness_remote_ffi.RcQuestionRequest
import uniffi.pled_harness_remote_ffi.RcSessionMeta
import uniffi.pled_harness_remote_ffi.RcSnapshot
import uniffi.pled_harness_remote_ffi.RcTaskInfo
import uniffi.pled_harness_remote_ffi.RcTranscriptItem
import uniffi.pled_harness_remote_ffi.RcUploadedFile

/** Events surfaced to the foreground service for lock-screen-safe notifications. */
sealed interface MonitorEvent {
    data class ConnectionChanged(val state: ConnectionUiState) : MonitorEvent
    data class PermissionNeeded(val count: Int) : MonitorEvent
    data class QuestionNeeded(val count: Int) : MonitorEvent
}

/**
 * Coordinates the native UniFFI [RcEngineClient] on [Dispatchers.IO] and converts push callbacks
 * from [RcEventListener] into immutable [StateFlow] snapshots.
 *
 * Gracefully handles [UnsatisfiedLinkError] when `libpled_harness_remote_ffi.so` has not yet been
 * compiled with `cargo ndk`.
 */
class RcRepository(
    private val stateDir: String,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val engineFactory: (String, RcEventListener) -> RcEngineClient = { dir, listener ->
        UniFFiRcEngineClient(dir, KeyVaultImpl(), listener)
    },
) : AutoCloseable {

    data class LiveEvents(
        val connection: ConnectionUiState = ConnectionUiState(),
        val activeSessionId: String? = null,
        val sessions: List<SessionUiState> = emptyList(),
        val sessionsLoaded: Boolean = false,
        val sessionStatuses: Map<String, SessionStatusUi> = emptyMap(),
        val transcript: List<TranscriptItemUiState> = emptyList(),
        val pendingPermissions: List<PermissionUiState> = emptyList(),
        val pendingQuestions: List<QuestionUiState> = emptyList(),
        val tasks: List<TaskUiState> = emptyList(),
        val models: List<ModelUiState> = emptyList(),
        val authProviders: List<AuthUiState> = emptyList(),
        val turnActive: Boolean = false,
    )

    data class HistoryPageUi(
        val items: List<TranscriptItemUiState>,
        val hasMore: Boolean,
    )

    data class AttachedSessionResult(
        val snapshot: RcSnapshot,
        val transcript: List<TranscriptItemUiState>,
        val hasMoreHistory: Boolean,
    )

    private val _liveEvents = MutableStateFlow(LiveEvents())
    val liveEvents: StateFlow<LiveEvents> = _liveEvents.asStateFlow()

    private val _errors = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val errors: SharedFlow<String> = _errors.asSharedFlow()

    private val _monitorEvents = MutableSharedFlow<MonitorEvent>(extraBufferCapacity = 16)
    val monitorEvents: SharedFlow<MonitorEvent> = _monitorEvents.asSharedFlow()

    private val _nativeUnavailable = MutableStateFlow<String?>(null)
    val nativeUnavailable: StateFlow<String?> = _nativeUnavailable.asStateFlow()

    @Volatile
    private var engine: RcEngineClient? = null

    private val listener = object : RcEventListener {
        override fun onConnectionState(state: RcConnectionState) {
            val uiState = state.toUi()
            _liveEvents.update { current ->
                current.copy(
                    connection = uiState,
                    turnActive = if (uiState.kind == ConnectionBadgeKind.DISCONNECTED) false else current.turnActive,
                )
            }
            _monitorEvents.tryEmit(MonitorEvent.ConnectionChanged(uiState))
        }

        override fun onSessionsChanged(sessions: List<RcSessionMeta>) {
            val incoming = sessions.map { it.toUi() }
            _liveEvents.update { current ->
                current.copy(
                    sessions = RcStateReducers.upsertSession(
                        current.sessions,
                        incoming,
                        current.sessionStatuses,
                    ),
                    sessionsLoaded = true,
                )
            }
        }

        override fun onSessionStatus(sessionId: String, status: String) {
            val parsed = SessionStatusUi.fromWire(status)
            _liveEvents.update { current ->
                val updatedStatuses = current.sessionStatuses + (sessionId to parsed)
                val updatedSessions = RcStateReducers.sortSessions(current.sessions, updatedStatuses)
                current.copy(
                    sessionStatuses = updatedStatuses,
                    sessions = updatedSessions,
                )
            }
        }

        override fun onTranscriptUpdate(items: List<RcTranscriptItem>) {
            val incoming = items.map { it.toUi() }
            _liveEvents.update { current ->
                val merged = RcStateReducers.mergeTranscript(current.transcript, incoming)
                val active = merged.any { (it.isAssistant || it.isReasoning || it.isToolCall) && !it.complete }
                current.copy(transcript = merged, turnActive = active)
            }
        }

        override fun onPermissionRequest(request: RcPermissionRequest) {
            val ui = request.toUi()
            val newCount = run {
                var size = 0
                _liveEvents.update { current ->
                    val filtered = current.pendingPermissions.filterNot { it.id == ui.id } + ui
                    size = filtered.size
                    current.copy(pendingPermissions = filtered)
                }
                size
            }
            _monitorEvents.tryEmit(MonitorEvent.PermissionNeeded(newCount))
        }

        override fun onQuestionRequest(request: RcQuestionRequest) {
            val ui = request.toUi()
            val newCount = run {
                var size = 0
                _liveEvents.update { current ->
                    val filtered = current.pendingQuestions.filterNot { it.id == ui.id } + ui
                    size = filtered.size
                    current.copy(pendingQuestions = filtered)
                }
                size
            }
            _monitorEvents.tryEmit(MonitorEvent.QuestionNeeded(newCount))
        }

        override fun onTaskUpdate(task: RcTaskInfo) {
            val ui = task.toUi()
            _liveEvents.update { current ->
                current.copy(tasks = RcStateReducers.upsertTask(current.tasks, ui))
            }
        }

        override fun onModelsUpdated(models: List<RcModelInfo>) {
            _liveEvents.update { current ->
                current.copy(models = models.map { it.toUi() })
            }
        }

        override fun onAuthUpdated(auth: RcAuthInfo) {
            val ui = auth.toUi()
            _liveEvents.update { current ->
                val updated = current.authProviders.filterNot { it.id == ui.id } + ui
                current.copy(authProviders = updated.sortedBy { it.displayName })
            }
        }

        override fun onError(message: String) {
            _errors.tryEmit(message)
        }
    }

    private suspend fun <T> withEngine(block: (RcEngineClient) -> T): Result<T> =
        withContext(ioDispatcher) {
            val instance = try {
                ensureEngine()
            } catch (err: UnsatisfiedLinkError) {
                val msg = MISSING_NATIVE_MESSAGE
                _nativeUnavailable.value = msg
                return@withContext Result.failure(IllegalStateException(msg, err))
            } catch (err: LinkageError) {
                val msg = MISSING_NATIVE_MESSAGE
                _nativeUnavailable.value = msg
                return@withContext Result.failure(IllegalStateException(msg, err))
            } catch (err: Throwable) {
                val msg = err.message ?: "Failed to initialize remote engine."
                _nativeUnavailable.value = msg
                return@withContext Result.failure(err)
            }

            try {
                Result.success(block(instance))
            } catch (err: Throwable) {
                Result.failure(err)
            }
        }

    @Synchronized
    private fun ensureEngine(): RcEngineClient {
        engine?.let { return it }
        java.io.File(stateDir).mkdirs()
        val created = engineFactory(stateDir, listener)
        engine = created
        _nativeUnavailable.value = null
        return created
    }

    suspend fun probeEngine(): Result<UInt> = withEngine { it.protocolVersion() }

    suspend fun listHosts(): Result<List<HostUiState>> =
        withEngine { eng -> eng.listHosts().map { it.toUi(activeHostName = null) } }

    suspend fun pairHost(code: String, deviceName: String, label: String?): Result<HostUiState> =
        withEngine { eng ->
            _liveEvents.update { it.copy(sessions = emptyList(), sessionsLoaded = false) }
            val info = eng.pairHost(code, deviceName, label?.trim()?.ifEmpty { null })
            info.toUi(activeHostName = info.name)
        }

    suspend fun connectHost(hostName: String): Result<HostUiState> =
        withEngine { eng ->
            _liveEvents.update { it.copy(sessions = emptyList(), sessionsLoaded = false) }
            val info = eng.connectHost(hostName)
            info.toUi(activeHostName = info.name)
        }

    suspend fun disconnect(): Result<Unit> =
        withEngine { eng ->
            eng.disconnect()
            _liveEvents.update {
                it.copy(
                    connection = ConnectionUiState(kind = ConnectionBadgeKind.DISCONNECTED),
                    activeSessionId = null,
                    sessions = emptyList(),
                    sessionsLoaded = false,
                    sessionStatuses = emptyMap(),
                    transcript = emptyList(),
                    turnActive = false,
                    pendingPermissions = emptyList(),
                    pendingQuestions = emptyList(),
                )
            }
        }

    suspend fun removeHost(hostName: String): Result<Unit> =
        withEngine { eng -> eng.removeHost(hostName) }

    suspend fun checkConnection(): Result<Boolean> =
        withEngine { eng -> eng.checkConnection() }

    suspend fun listSessions(limit: UInt = 100u, cwd: String? = null): Result<List<SessionUiState>> =
        withEngine { eng ->
            val raw = eng.listSessions(limit, cwd).map { it.toUi() }
            var sortedResult: List<SessionUiState> = raw
            _liveEvents.update { current ->
                val mergedStatuses = current.sessionStatuses.toMutableMap()
                for (session in raw) {
                    if (session.status.isActive || session.id !in mergedStatuses) {
                        mergedStatuses[session.id] = session.status
                    }
                }
                val sorted = RcStateReducers.sortSessions(raw, mergedStatuses)
                sortedResult = sorted
                current.copy(
                    sessions = sorted,
                    sessionsLoaded = true,
                    sessionStatuses = mergedStatuses,
                )
            }
            sortedResult
        }

    suspend fun searchSessions(query: String): Result<List<SessionUiState>> =
        withEngine { eng ->
            RcStateReducers.sortSessions(
                eng.searchSessions(query).map { it.toUi() },
                _liveEvents.value.sessionStatuses,
            )
        }

    suspend fun createSession(cwd: String): Result<RcSnapshot> =
        withEngine { eng -> eng.createSession(cwd) }.onSuccess(::applySnapshot)

    suspend fun attachSession(id: String): Result<RcSnapshot> =
        withEngine { eng -> eng.attachSession(id) }.onSuccess(::applySnapshot)

    suspend fun attachSessionWindow(
        id: String,
        historyLimit: UInt? = 40u,
        afterItemSeq: ULong? = null,
        cachedItems: List<TranscriptItemUiState> = emptyList(),
        cachedHasMore: Boolean = false,
    ): Result<AttachedSessionResult> =
        withEngine { eng ->
            val snap = eng.attachSessionWindow(id, historyLimit, afterItemSeq)
            val snapItems = snap.transcript.map { it.toUi() }.sortedBy { it.seq }
            val reconciled = RcStateReducers.reconcileTranscript(
                cachedItems = cachedItems,
                cachedHasMore = cachedHasMore,
                snapItems = snapItems,
                snapHasMore = snap.hasMoreHistory,
            )
            applySnapshotReconciled(snap, reconciled.items)
            AttachedSessionResult(
                snapshot = snap,
                transcript = reconciled.items,
                hasMoreHistory = reconciled.hasMoreHistory,
            )
        }

    suspend fun cloneSession(
        id: String,
        uptoItemSeq: Long?,
        exclusive: Boolean,
        name: String?,
    ): Result<SessionUiState> =
        withEngine { eng ->
            eng.cloneSession(id, uptoItemSeq?.toULong(), exclusive, name?.trim()?.ifEmpty { null }).toUi()
        }

    suspend fun renameSession(id: String, name: String?): Result<SessionUiState> =
        withEngine { eng -> eng.renameSession(id, name?.trim()?.ifEmpty { null }).toUi() }

    suspend fun archiveSession(id: String, archived: Boolean): Result<SessionUiState> =
        withEngine { eng -> eng.archiveSession(id, archived).toUi() }

    suspend fun deleteSession(id: String): Result<Unit> =
        withEngine { eng -> eng.deleteSession(id) }

    suspend fun loadOlderHistory(beforeSeq: Long?, limit: UInt = 40u): Result<HistoryPageUi> =
        withEngine { eng ->
            val page = eng.loadOlderHistoryPage(beforeSeq?.toULong(), limit)
            val older = page.items.map { it.toUi() }
            _liveEvents.update { current ->
                current.copy(transcript = RcStateReducers.mergeTranscript(current.transcript, older))
            }
            HistoryPageUi(items = older, hasMore = page.hasMore)
        }

    suspend fun sendMessage(
        text: String,
        attachments: List<RcAttachment> = emptyList(),
        messageId: String? = null,
    ): Result<Unit> =
        withEngine { eng ->
            eng.sendMessage(text, attachments, messageId)
            _liveEvents.update { it.copy(turnActive = true) }
        }

    suspend fun uploadFile(name: String, mime: String, bytes: ByteArray): Result<RcUploadedFile> =
        withEngine { eng -> eng.uploadFile(name, mime, bytes) }

    suspend fun interrupt(): Result<Unit> =
        withEngine { eng ->
            eng.interrupt()
            _liveEvents.update { it.copy(turnActive = false) }
        }

    suspend fun replyPermission(
        requestId: String,
        decision: RcPermissionDecision,
        reason: String?,
    ): Result<Unit> =
        withEngine { eng ->
            eng.replyPermission(requestId, decision, reason?.trim()?.ifEmpty { null })
            _liveEvents.update { current ->
                current.copy(pendingPermissions = current.pendingPermissions.filterNot { it.id == requestId })
            }
        }

    suspend fun replyQuestion(requestId: String, answer: RcQuestionAnswer): Result<Unit> =
        withEngine { eng ->
            eng.replyQuestion(requestId, answer)
            _liveEvents.update { current ->
                current.copy(pendingQuestions = current.pendingQuestions.filterNot { it.id == requestId })
            }
        }

    suspend fun listModels(): Result<List<ModelUiState>> =
        withEngine { eng ->
            val models = eng.listModels().map { it.toUi() }
            _liveEvents.update { it.copy(models = models) }
            models
        }

    suspend fun refreshModels(): Result<List<ModelUiState>> =
        withEngine { eng ->
            val models = eng.refreshModels().map { it.toUi() }
            _liveEvents.update { it.copy(models = models) }
            models
        }

    suspend fun setModel(provider: String, model: String): Result<Unit> =
        withEngine { eng -> eng.setModel(provider, model) }

    suspend fun setEffort(effort: String): Result<Unit> =
        withEngine { eng -> eng.setEffort(effort) }

    suspend fun setMode(mode: String): Result<Unit> =
        withEngine { eng -> eng.setMode(mode) }

    suspend fun listAuth(): Result<List<AuthUiState>> =
        withEngine { eng ->
            val providers = eng.listAuth().map { it.toUi() }.sortedBy { it.displayName }
            _liveEvents.update { it.copy(authProviders = providers) }
            providers
        }

    suspend fun setApiKey(
        provider: String,
        key: String,
        newAccount: Boolean,
    ): Result<List<AuthUiState>> =
        withEngine { eng ->
            val providers = eng.setApiKey(provider, key, newAccount).map { it.toUi() }.sortedBy { it.displayName }
            _liveEvents.update { it.copy(authProviders = providers) }
            providers
        }

    suspend fun listTasks(): Result<List<TaskUiState>> =
        withEngine { eng ->
            val tasks = eng.listTasks().map { it.toUi() }
            _liveEvents.update { it.copy(tasks = tasks) }
            tasks
        }

    suspend fun getSnapshot(): Result<RcSnapshot> =
        withEngine { eng -> eng.getSnapshot() }.onSuccess(::applySnapshot)

    private fun applySnapshot(snapshot: RcSnapshot) {
        applySnapshotReconciled(snapshot, snapshot.transcript.map { it.toUi() }.sortedBy { it.seq })
    }

    private fun applySnapshotReconciled(
        snapshot: RcSnapshot,
        reconciledTranscript: List<TranscriptItemUiState>,
    ) {
        _liveEvents.update { current ->
            val metaUi = snapshot.meta?.toUi()
            val incomingConn = snapshot.connection.toUi()
            val resolvedConn = if (
                current.connection.kind == ConnectionBadgeKind.CONNECTED &&
                incomingConn.kind == ConnectionBadgeKind.CONNECTING
            ) {
                current.connection
            } else {
                incomingConn
            }
            val updatedStatuses = if (metaUi != null) {
                val derivedStatus = when {
                    snapshot.pendingPermissions.isNotEmpty() || snapshot.pendingQuestions.isNotEmpty() ->
                        SessionStatusUi.NEEDS_INPUT
                    snapshot.turnActive -> SessionStatusUi.WORKING
                    else -> SessionStatusUi.IDLE
                }
                current.sessionStatuses + (metaUi.id to derivedStatus)
            } else {
                current.sessionStatuses
            }
            current.copy(
                connection = resolvedConn,
                activeSessionId = metaUi?.id ?: current.activeSessionId,
                sessionStatuses = updatedStatuses,
                sessions = if (metaUi != null) {
                    RcStateReducers.upsertSession(current.sessions, listOf(metaUi), updatedStatuses)
                } else {
                    current.sessions
                },
                transcript = reconciledTranscript,
                pendingPermissions = snapshot.pendingPermissions.map { it.toUi() },
                pendingQuestions = snapshot.pendingQuestions.map { it.toUi() },
                tasks = snapshot.tasks.map { it.toUi() },
                turnActive = snapshot.turnActive,
            )
        }
    }

    override fun close() {
        try {
            engine?.close()
        } catch (_: Throwable) {
        }
        engine = null
    }

    companion object {
        const val MISSING_NATIVE_MESSAGE =
            "Native library libpled_harness_remote_ffi.so is not bundled in this build. " +
                "Build it with: cargo ndk -t arm64-v8a -P 26 -o app/src/main/jniLibs " +
                "build -p pled-harness-remote-ffi --release"
    }
}
