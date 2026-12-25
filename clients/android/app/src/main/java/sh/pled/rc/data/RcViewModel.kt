package sh.pled.rc.data

import android.app.Application
import android.content.ContentResolver
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.runtime.Stable
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import sh.pled.rc.service.SessionMonitorService
import uniffi.pled_harness_remote_ffi.RcAttachment
import uniffi.pled_harness_remote_ffi.RcPermissionDecision
import uniffi.pled_harness_remote_ffi.RcQuestionAnswer
import uniffi.pled_harness_remote_ffi.RcSnapshot
import java.io.ByteArrayOutputStream
import java.util.concurrent.atomic.AtomicBoolean

@Stable
class RcViewModel(application: Application) : AndroidViewModel(application) {

    private val appContext = application.applicationContext
    private val startupCache = StartupCache(appContext)
    private val sessionCache = SessionTranscriptCache(appContext)
    private val prefs = PreferencesStore(appContext)
    private val repository = RcRepository(
        stateDir = appContext.filesDir.resolve("pled-rc").absolutePath,
    )

    private val initialCache = startupCache.loadSnapshot()
    private val initialTargetHost = initialCache.hosts.firstOrNull { it.name == initialCache.lastActiveHost }
        ?: initialCache.hosts.firstOrNull()
    private val initialAutoConnect = initialCache.autoConnectLastHost && initialTargetHost != null
    private val _uiState = MutableStateFlow(
        RcUiState(
            destination = if (initialAutoConnect) AppDestination.Sessions else AppDestination.Hosts,
            visualSettings = initialCache.visualSettings,
            autoConnectLastHost = initialCache.autoConnectLastHost,
            deviceName = initialCache.deviceName ?: PreferencesStore.defaultDeviceName(),
            activeHostName = if (initialAutoConnect) initialTargetHost?.name else initialCache.lastActiveHost,
            connection = if (initialAutoConnect) {
                ConnectionUiState(
                    kind = ConnectionBadgeKind.CONNECTING,
                    hostName = initialTargetHost?.name,
                    machineName = initialTargetHost?.machineName,
                )
            } else {
                ConnectionUiState()
            },
            hosts = RcStateReducers.upsertHostSelection(
                initialCache.hosts,
                if (initialAutoConnect) initialTargetHost?.name else initialCache.lastActiveHost,
            ),
            hostsLoaded = initialCache.hasHostsCache,
            sessions = initialCache.sessionsForLastHost,
        ),
    )
    val uiState: StateFlow<RcUiState> = _uiState.asStateFlow()

    private val attachedImages = mutableListOf<RcAttachment>()
    private var returnDestination: AppDestination = AppDestination.Hosts
    private var errorDismissJob: Job? = null
    private var noticeDismissJob: Job? = null
    private var openSessionJob: Job? = null
    private var cacheSaveJob: Job? = null
    private val started = AtomicBoolean(false)
    private var didAutoConnect = false
    private var userDisconnected = false

    init {
        observeRepository()
    }

    fun onFirstFrameRendered() {
        if (!started.compareAndSet(false, true)) return
        bootstrap()
    }

    private fun observeRepository() {
        viewModelScope.launch {
            repository.nativeUnavailable.collect { reason ->
                _uiState.update {
                    it.copy(
                        nativeAvailable = reason == null,
                        nativeUnavailableReason = reason,
                    )
                }
            }
        }
        viewModelScope.launch {
            repository.liveEvents.drop(1).collect { live ->
                _uiState.update { current ->
                    val updatedActiveSession = current.activeSession?.let { active ->
                        live.sessions.firstOrNull { it.id == active.id } ?: active
                    }
                    val liveMachine = live.connection.machineName
                    val liveHostName = live.connection.hostName
                    val updatedHosts = if (
                        live.connection.kind == ConnectionBadgeKind.CONNECTED &&
                        !liveHostName.isNullOrBlank() &&
                        !liveMachine.isNullOrBlank() &&
                        current.hosts.any { it.name == liveHostName && it.machineName != liveMachine }
                    ) {
                        current.hosts.map { h ->
                            if (h.name == liveHostName) h.copy(machineName = liveMachine) else h
                        }.also { startupCache.saveHosts(it) }
                    } else {
                        current.hosts
                    }
                    val resolvedConnection = if (
                        live.connection.machineName == null &&
                        !liveHostName.isNullOrBlank()
                    ) {
                        val known = updatedHosts.firstOrNull { it.name == liveHostName }?.machineName
                        if (known != null) live.connection.copy(machineName = known) else live.connection
                    } else {
                        live.connection
                    }
                    val matchesActiveSession = live.activeSessionId != null &&
                        live.activeSessionId == current.activeSession?.id
                    if (matchesActiveSession && live.transcript != current.transcript && !current.isSyncingSession) {
                        schedulePersistActiveSessionCache()
                    }
                    current.copy(
                        connection = resolvedConnection,
                        hosts = updatedHosts,
                        sessions = if (current.searchQuery.isBlank() && live.sessionsLoaded) {
                            live.sessions
                        } else {
                            current.sessions
                        },
                        sessionStatuses = live.sessionStatuses,
                        activeSession = updatedActiveSession,
                        transcript = if (matchesActiveSession) live.transcript else current.transcript,
                        pendingPermissions = if (matchesActiveSession) live.pendingPermissions else current.pendingPermissions,
                        pendingQuestions = if (matchesActiveSession) live.pendingQuestions else current.pendingQuestions,
                        tasks = if (matchesActiveSession) live.tasks else current.tasks,
                        models = live.models,
                        authProviders = live.authProviders,
                        turnActive = if (matchesActiveSession) live.turnActive else current.turnActive,
                    )
                }
            }
        }
        viewModelScope.launch {
            repository.errors.collect { message ->
                showError(message)
            }
        }
        viewModelScope.launch {
            repository.monitorEvents.collect { event ->
                when (event) {
                    is MonitorEvent.ConnectionChanged -> SessionMonitorService.syncConnection(appContext, event.state)
                    is MonitorEvent.PermissionNeeded -> SessionMonitorService.notifyPermission(appContext, event.count)
                    is MonitorEvent.QuestionNeeded -> SessionMonitorService.notifyQuestion(appContext, event.count)
                }
            }
        }
    }

    private fun bootstrap() {
        viewModelScope.launch {
            if (!initialCache.hasVisualSettings || !initialCache.hasAutoConnectPref) {
                val savedName = prefs.deviceName.first()
                val lastHost = prefs.lastActiveHost.first()
                val savedVisual = prefs.visualSettings.first()
                val autoConnect = prefs.autoConnectLastHost.first()
                startupCache.saveDeviceName(savedName)
                startupCache.saveLastActiveHost(lastHost)
                startupCache.saveVisualSettings(savedVisual)
                startupCache.saveAutoConnectLastHost(autoConnect)
                val cachedSessions = if (lastHost != null && _uiState.value.sessions.isEmpty()) {
                    startupCache.loadSessions(lastHost)
                } else {
                    null
                }
                _uiState.update { current ->
                    current.copy(
                        deviceName = savedName,
                        autoConnectLastHost = autoConnect,
                        activeHostName = lastHost ?: current.activeHostName,
                        visualSettings = savedVisual,
                        hosts = RcStateReducers.upsertHostSelection(
                            current.hosts,
                            lastHost ?: current.activeHostName,
                        ),
                        sessions = cachedSessions ?: current.sessions,
                    )
                }
            }
            val loadedHosts = fetchHosts()
            val current = _uiState.value
            if (
                current.autoConnectLastHost &&
                !didAutoConnect &&
                !userDisconnected &&
                current.pendingDeepLink == null &&
                current.destination !is AppDestination.Pair &&
                loadedHosts.isNotEmpty()
            ) {
                val target = loadedHosts.firstOrNull { it.name == current.activeHostName }
                    ?: loadedHosts.first()
                didAutoConnect = true
                connectHost(target.name, isAutoConnect = true)
            } else if (
                !current.autoConnectLastHost &&
                current.connection.kind == ConnectionBadgeKind.CONNECTING &&
                current.destination == AppDestination.Sessions &&
                current.sessions.isEmpty()
            ) {
                _uiState.update {
                    it.copy(
                        destination = AppDestination.Hosts,
                        connection = ConnectionUiState(),
                    )
                }
            }
        }
    }

    private suspend fun fetchHosts(): List<HostUiState> {
        val outcome = repository.listHosts()
        return outcome.fold(
            onSuccess = { list ->
                startupCache.saveHosts(list)
                _uiState.update { current ->
                    current.copy(
                        hosts = RcStateReducers.upsertHostSelection(list, current.activeHostName),
                        hostsLoaded = true,
                    )
                }
                list
            },
            onFailure = { err ->
                _uiState.update { it.copy(hostsLoaded = true) }
                if (repository.nativeUnavailable.value == null) {
                    setError(err.message ?: "Failed to load paired hosts.")
                }
                _uiState.value.hosts
            },
        )
    }

    fun refreshHosts() {
        viewModelScope.launch {
            fetchHosts()
        }
    }

    /**
     * Handles an incoming `pled://pair/1/...` deep link.
     * Security invariant: NEVER auto-pairs; only validates and pre-fills the pairing confirmation sheet.
     */
    fun onDeepLink(rawUrl: String?) {
        if (rawUrl.isNullOrBlank()) return
        when (val result = DeepLinkParser.parse(rawUrl)) {
            is DeepLinkParser.ParseResult.Valid -> {
                _uiState.update {
                    it.copy(
                        destination = AppDestination.Pair(prefillCode = result.pairing.canonicalCode),
                        pendingDeepLink = result.pairing,
                        errorBanner = null,
                    )
                }
            }
            is DeepLinkParser.ParseResult.Invalid -> {
                setError(result.reason)
            }
        }
    }

    fun dismissPendingDeepLink() {
        _uiState.update { it.copy(pendingDeepLink = null) }
    }

    fun navigate(destination: AppDestination) {
        _uiState.update { it.copy(destination = destination) }
    }

    fun openAppSettings() {
        val current = _uiState.value.destination
        if (current !is AppDestination.Settings) {
            returnDestination = current
            _uiState.update { it.copy(destination = AppDestination.Settings, showSettingsSheet = false) }
        }
    }

    fun navigateBack() {
        val prevDest = _uiState.value.destination
        if (prevDest is AppDestination.Chat) {
            persistActiveSessionCacheNow()
        }
        _uiState.update { current ->
            val next = when (current.destination) {
                is AppDestination.Settings -> returnDestination
                is AppDestination.Chat -> AppDestination.Sessions
                is AppDestination.Sessions -> AppDestination.Hosts
                is AppDestination.Pair -> AppDestination.Hosts
                AppDestination.Hosts -> AppDestination.Hosts
            }
            current.copy(destination = next)
        }
    }

    private fun updateVisualSettings(transform: (AppVisualSettings) -> AppVisualSettings) {
        val next = transform(_uiState.value.visualSettings)
        _uiState.update { it.copy(visualSettings = next) }
        startupCache.saveVisualSettings(next)
        viewModelScope.launch { prefs.saveVisualSettings(next) }
    }

    fun setDarkTheme(dark: Boolean) = updateVisualSettings { it.copy(isDarkTheme = dark) }

    fun toggleTheme() = updateVisualSettings { it.copy(isDarkTheme = !it.isDarkTheme) }

    fun setUiScale(scale: Float) = updateVisualSettings {
        it.copy(uiScale = AppVisualSettings.clampUiScale(scale))
    }

    fun stepUiScale(steps: Int) = updateVisualSettings {
        it.copy(
            uiScale = AppVisualSettings.stepScale(
                it.uiScale,
                steps,
                AppVisualSettings.UI_SCALE_MIN,
                AppVisualSettings.UI_SCALE_MAX,
            ),
        )
    }

    fun setFontScale(scale: Float) = updateVisualSettings {
        it.copy(fontScale = AppVisualSettings.clampFontScale(scale))
    }

    fun stepFontScale(steps: Int) = updateVisualSettings {
        it.copy(
            fontScale = AppVisualSettings.stepScale(
                it.fontScale,
                steps,
                AppVisualSettings.FONT_SCALE_MIN,
                AppVisualSettings.FONT_SCALE_MAX,
            ),
        )
    }

    fun setCodeFontScale(scale: Float) = updateVisualSettings {
        it.copy(codeFontScale = AppVisualSettings.clampCodeFontScale(scale))
    }

    fun stepCodeFontScale(steps: Int) = updateVisualSettings {
        it.copy(
            codeFontScale = AppVisualSettings.stepScale(
                it.codeFontScale,
                steps,
                AppVisualSettings.CODE_FONT_SCALE_MIN,
                AppVisualSettings.CODE_FONT_SCALE_MAX,
            ),
        )
    }

    fun setDensity(density: UiDensity) = updateVisualSettings { it.copy(density = density) }

    fun setShowThinkingExpanded(expanded: Boolean) = updateVisualSettings {
        it.copy(showThinkingExpanded = expanded)
    }

    fun setWrapCodeLines(wrap: Boolean) = updateVisualSettings { it.copy(wrapCodeLines = wrap) }

    fun resetVisualSettings() = updateVisualSettings { AppVisualSettings() }

    fun updateDeviceName(name: String) {
        _uiState.update { it.copy(deviceName = name) }
        startupCache.saveDeviceName(name)
        viewModelScope.launch { prefs.setDeviceName(name) }
    }

    fun setAutoConnectLastHost(enabled: Boolean) {
        _uiState.update { it.copy(autoConnectLastHost = enabled) }
        startupCache.saveAutoConnectLastHost(enabled)
        viewModelScope.launch { prefs.setAutoConnectLastHost(enabled) }
    }

    fun onAppForeground() {
        val current = _uiState.value
        if (current.activeHostName == null || current.connection.kind == ConnectionBadgeKind.DISCONNECTED) {
            return
        }
        viewModelScope.launch {
            repository.checkConnection()
                .onSuccess { healthy ->
                    if (healthy) {
                        refreshSessions()
                    }
                }
        }
    }

    fun pairHost(code: String, deviceName: String, label: String?) {
        val parsed = DeepLinkParser.parse(code)
        if (parsed is DeepLinkParser.ParseResult.Invalid) {
            setError(parsed.reason)
            return
        }
        val canonical = (parsed as DeepLinkParser.ParseResult.Valid).pairing.canonicalCode
        viewModelScope.launch {
            _uiState.update { it.copy(isBusy = true, errorBanner = null, pendingDeepLink = null) }
            prefs.setDeviceName(deviceName)
            repository.pairHost(canonical, deviceName.trim(), label)
                .onSuccess { host ->
                    startupCache.saveDeviceName(deviceName)
                    startupCache.saveLastActiveHost(host.name)
                    prefs.setLastActiveHost(host.name)
                    _uiState.update { current ->
                        current.copy(
                            isBusy = false,
                            activeHostName = host.name,
                            destination = AppDestination.Sessions,
                        )
                    }
                    showNotice("Paired with ${host.displayName}.")
                    refreshHosts()
                    refreshSessions()
                    loadModelsAndAuth()
                }
                .onFailure { err ->
                    _uiState.update { it.copy(isBusy = false) }
                    showError(err.message ?: "Pairing failed.")
                }
        }
    }

    fun connectHost(hostName: String, isAutoConnect: Boolean = false) {
        if (!isAutoConnect) {
            userDisconnected = false
        }
        val cachedForHost = startupCache.loadSessions(hostName)
        viewModelScope.launch {
            _uiState.update { current ->
                current.copy(
                    isBusy = true,
                    errorBanner = null,
                    sessions = if (current.activeHostName != hostName || current.sessions.isEmpty()) {
                        cachedForHost
                    } else {
                        current.sessions
                    },
                )
            }
            repository.connectHost(hostName)
                .onSuccess { host ->
                    startupCache.saveLastActiveHost(host.name)
                    prefs.setLastActiveHost(host.name)
                    _uiState.update { current ->
                        val updatedHosts = RcStateReducers.upsertHostSelection(
                            current.hosts.map { h ->
                                if (h.name == host.name && !host.machineName.isNullOrBlank()) {
                                    h.copy(machineName = host.machineName)
                                } else {
                                    h
                                }
                            },
                            host.name,
                        )
                        if (!host.machineName.isNullOrBlank()) {
                            startupCache.saveHosts(updatedHosts)
                        }
                        val nextDest = if (
                            !isAutoConnect ||
                            current.destination == AppDestination.Hosts ||
                            current.destination == AppDestination.Sessions
                        ) {
                            AppDestination.Sessions
                        } else {
                            current.destination
                        }
                        current.copy(
                            isBusy = false,
                            activeHostName = host.name,
                            hosts = updatedHosts,
                            destination = nextDest,
                        )
                    }
                    refreshSessions()
                    loadModelsAndAuth()
                }
                .onFailure { err ->
                    _uiState.update { current ->
                        val nextDest = if (
                            isAutoConnect &&
                            current.sessions.isEmpty() &&
                            current.destination == AppDestination.Sessions
                        ) {
                            AppDestination.Hosts
                        } else {
                            current.destination
                        }
                        current.copy(isBusy = false, destination = nextDest)
                    }
                    showError(err.message ?: "Connection failed.")
                }
        }
    }

    fun disconnect() {
        userDisconnected = true
        viewModelScope.launch {
            repository.disconnect()
                .onSuccess {
                    _uiState.update {
                        it.copy(
                            activeSession = null,
                            transcript = emptyList(),
                            pendingPermissions = emptyList(),
                            pendingQuestions = emptyList(),
                            tasks = emptyList(),
                            turnActive = false,
                            destination = AppDestination.Hosts,
                        )
                    }
                }
                .onFailure { err -> setError(err.message ?: "Failed to disconnect.") }
        }
    }

    fun removeHost(hostName: String) {
        viewModelScope.launch {
            repository.removeHost(hostName)
                .onSuccess {
                    startupCache.clearSessions(hostName)
                    sessionCache.clearHost(hostName)
                    _uiState.update { current ->
                        val nextActive = if (current.activeHostName == hostName) null else current.activeHostName
                        val nextHosts = current.hosts.filterNot { it.name == hostName }
                        startupCache.saveHosts(nextHosts)
                        if (nextActive == null) {
                            startupCache.saveLastActiveHost(null)
                            viewModelScope.launch { prefs.setLastActiveHost(null) }
                        }
                        current.copy(
                            activeHostName = nextActive,
                            hosts = nextHosts,
                        )
                    }
                    showNotice("Removed host $hostName.")
                }
                .onFailure { err -> setError(err.message ?: "Failed to remove host.") }
        }
    }

    fun refreshSessions() {
        viewModelScope.launch {
            _uiState.update { it.copy(isRefreshingSessions = true) }
            repository.listSessions()
                .onSuccess { list ->
                    _uiState.value.activeHostName?.let { activeHost ->
                        startupCache.saveSessions(activeHost, list)
                    }
                    _uiState.update { current ->
                        current.copy(
                            isRefreshingSessions = false,
                            sessions = if (current.searchQuery.isBlank()) list else RcStateReducers.filterSessions(list, current.searchQuery),
                        )
                    }
                }
                .onFailure { err ->
                    _uiState.update { it.copy(isRefreshingSessions = false) }
                    showError(err.message ?: "Failed to list sessions.")
                }
        }
    }

    fun updateSearchQuery(query: String) {
        _uiState.update { it.copy(searchQuery = query) }
        viewModelScope.launch {
            if (query.isBlank()) {
                refreshSessions()
            } else {
                repository.searchSessions(query)
                    .onSuccess { hits ->
                        _uiState.update { current ->
                            if (current.searchQuery == query) current.copy(sessions = hits) else current
                        }
                    }
                    .onFailure {
                        // Fall back to filtering live cached sessions.
                        val live = repository.liveEvents.value.sessions
                        _uiState.update { current ->
                            if (current.searchQuery == query) {
                                current.copy(sessions = RcStateReducers.filterSessions(live, query))
                            } else {
                                current
                            }
                        }
                    }
            }
        }
    }

    fun quickCreateSession(): Boolean {
        val current = _uiState.value
        val cwd = current.activeSession?.cwd?.takeIf { it.isNotBlank() }
            ?: current.sessions.firstOrNull()?.cwd?.takeIf { it.isNotBlank() }
            ?: current.availableCwds.firstOrNull()?.takeIf { it.isNotBlank() }
            ?: return false
        createSession(cwd)
        return true
    }

    fun createSession(cwd: String) {
        val trimmed = cwd.trim()
        if (trimmed.isEmpty()) {
            setError("Enter a workspace directory path.")
            return
        }
        viewModelScope.launch {
            _uiState.update { it.copy(isBusy = true, errorBanner = null) }
            repository.createSession(trimmed)
                .onSuccess { snap -> onSnapshotOpened(snap) }
                .onFailure { err ->
                    _uiState.update { it.copy(isBusy = false) }
                    showError(err.message ?: "Failed to create session.")
                }
        }
    }

    fun openSession(sessionId: String) {
        val currentState = _uiState.value
        if (currentState.openingSessionId == sessionId && currentState.isSyncingSession) return
        val listMeta = currentState.sessions.firstOrNull { it.id == sessionId }
        val hostName = currentState.activeHostName ?: currentState.connection.hostName
        val memCached = hostName?.let { sessionCache.peekMemory(it, sessionId) }
        openSessionJob?.cancel()
        openSessionJob = viewModelScope.launch {
            val cached = memCached ?: if (hostName != null) {
                withContext(Dispatchers.IO) { sessionCache.load(hostName, sessionId) }
            } else {
                null
            }
            attachedImages.clear()
            _uiState.update { current ->
                current.copy(
                    isBusy = false,
                    openingSessionId = null,
                    isSyncingSession = true,
                    activeSession = cached?.meta ?: listMeta ?: current.activeSession?.takeIf { it.id == sessionId },
                    transcript = cached?.items.orEmpty(),
                    hasMoreHistory = cached?.hasMoreHistory ?: false,
                    isLoadingHistory = false,
                    pendingPermissions = emptyList(),
                    pendingQuestions = emptyList(),
                    tasks = emptyList(),
                    turnActive = false,
                    pendingAttachments = emptyList(),
                    errorBanner = null,
                    destination = AppDestination.Chat(sessionId),
                )
            }
            val afterSeq = cached?.items?.lastOrNull()?.seq?.toULong()
            repository.attachSessionWindow(
                id = sessionId,
                historyLimit = INITIAL_HISTORY_CHUNK,
                afterItemSeq = afterSeq,
                cachedItems = cached?.items.orEmpty(),
                cachedHasMore = cached?.hasMoreHistory ?: false,
            )
                .onSuccess { result ->
                    val dest = _uiState.value.destination
                    if (dest !is AppDestination.Chat || dest.sessionId != sessionId) return@onSuccess
                    onReconciledSnapshotOpened(
                        result.snapshot,
                        result.transcript,
                        result.hasMoreHistory,
                    )
                    persistActiveSessionCacheNow()
                    loadModelsAndAuth()
                }
                .onFailure { err ->
                    val dest = _uiState.value.destination
                    if (dest is AppDestination.Chat && dest.sessionId == sessionId) {
                        _uiState.update { it.copy(isBusy = false, openingSessionId = null, isSyncingSession = false) }
                    }
                    showError(err.message ?: "Failed to open session.")
                }
        }
    }

    private fun onSnapshotOpened(snap: RcSnapshot) {
        onReconciledSnapshotOpened(
            snap = snap,
            transcript = snap.transcript.map { it.toUi() }.sortedBy { it.seq },
            hasMoreHistory = snap.hasMoreHistory,
        )
        persistActiveSessionCacheNow()
    }

    private fun onReconciledSnapshotOpened(
        snap: RcSnapshot,
        transcript: List<TranscriptItemUiState>,
        hasMoreHistory: Boolean,
    ) {
        val meta = snap.meta?.toUi()
        attachedImages.clear()
        _uiState.update { current ->
            val updatedSessions = if (meta != null) {
                RcStateReducers.upsertSession(current.sessions, listOf(meta), current.sessionStatuses)
            } else {
                current.sessions
            }
            if (meta != null && current.searchQuery.isBlank()) {
                current.activeHostName?.let { startupCache.saveSessions(it, updatedSessions) }
            }
            current.copy(
                isBusy = false,
                openingSessionId = null,
                isSyncingSession = false,
                activeSession = meta ?: current.activeSession,
                sessions = updatedSessions,
                transcript = transcript,
                hasMoreHistory = hasMoreHistory,
                pendingPermissions = snap.pendingPermissions.map { it.toUi() },
                pendingQuestions = snap.pendingQuestions.map { it.toUi() },
                tasks = snap.tasks.map { it.toUi() },
                turnActive = snap.turnActive,
                pendingAttachments = emptyList(),
                destination = AppDestination.Chat(meta?.id ?: (current.destination as? AppDestination.Chat)?.sessionId.orEmpty()),
            )
        }
    }

    fun cloneSession(id: String, uptoItemSeq: Long?, exclusive: Boolean, name: String?, openAfter: Boolean = false) {
        viewModelScope.launch {
            _uiState.update { it.copy(isBusy = true, errorBanner = null) }
            repository.cloneSession(id, uptoItemSeq, exclusive, name)
                .onSuccess { cloned ->
                    _uiState.update { current ->
                        val updatedSessions = RcStateReducers.upsertSession(current.sessions, listOf(cloned), current.sessionStatuses)
                        if (current.searchQuery.isBlank()) {
                            current.activeHostName?.let { startupCache.saveSessions(it, updatedSessions) }
                        }
                        current.copy(
                            isBusy = false,
                            sessions = updatedSessions,
                        )
                    }
                    showNotice("Created branch ${cloned.displayTitle}.")
                    if (openAfter) {
                        openSession(cloned.id)
                    }
                }
                .onFailure { err ->
                    _uiState.update { it.copy(isBusy = false) }
                    showError(err.message ?: "Failed to clone session.")
                }
        }
    }

    fun branchBeforeAndEdit(item: TranscriptItemUiState) {
        val sessionId = _uiState.value.activeSession?.id ?: return
        viewModelScope.launch {
            _uiState.update { it.copy(isBusy = true, errorBanner = null) }
            repository.cloneSession(sessionId, item.seq, exclusive = true, name = null)
                .onSuccess { cloned ->
                    repository.attachSession(cloned.id)
                        .onSuccess { snap ->
                            onSnapshotOpened(snap)
                            _uiState.update {
                                it.copy(composerText = item.text)
                            }
                            showNotice("Branched before message; edit and resend.")
                        }
                        .onFailure { err ->
                            _uiState.update { it.copy(isBusy = false) }
                            showError(err.message ?: "Failed to attach branch.")
                        }
                }
                .onFailure { err ->
                    _uiState.update { it.copy(isBusy = false) }
                    showError(err.message ?: "Failed to branch session.")
                }
        }
    }

    fun renameSession(id: String, name: String?) {
        viewModelScope.launch {
            repository.renameSession(id, name)
                .onSuccess { updated ->
                    _uiState.update { current ->
                        val updatedSessions = RcStateReducers.upsertSession(current.sessions, listOf(updated), current.sessionStatuses)
                        if (current.searchQuery.isBlank()) {
                            current.activeHostName?.let { startupCache.saveSessions(it, updatedSessions) }
                        }
                        current.copy(
                            sessions = updatedSessions,
                            activeSession = if (current.activeSession?.id == id) updated else current.activeSession,
                        )
                    }
                }
                .onFailure { err -> setError(err.message ?: "Failed to rename session.") }
        }
    }

    fun archiveSession(id: String, archived: Boolean = true) {
        viewModelScope.launch {
            repository.archiveSession(id, archived)
                .onSuccess {
                    refreshSessions()
                    showNotice(if (archived) "Session archived." else "Session restored.")
                }
                .onFailure { err -> setError(err.message ?: "Failed to archive session.") }
        }
    }

    fun deleteSession(id: String) {
        viewModelScope.launch {
            repository.deleteSession(id)
                .onSuccess {
                    _uiState.value.activeHostName?.let { host ->
                        sessionCache.removeSession(host, id)
                    }
                    _uiState.update { current ->
                        val updatedSessions = current.sessions.filterNot { it.id == id }
                        if (current.searchQuery.isBlank()) {
                            current.activeHostName?.let { startupCache.saveSessions(it, updatedSessions) }
                        }
                        current.copy(
                            sessions = updatedSessions,
                            activeSession = if (current.activeSession?.id == id) null else current.activeSession,
                            destination = if (current.activeSession?.id == id) AppDestination.Sessions else current.destination,
                        )
                    }
                    showNotice("Session deleted.")
                }
                .onFailure { err -> setError(err.message ?: "Failed to delete session.") }
        }
    }

    fun loadOlderHistory() {
        val current = _uiState.value
        if (current.isLoadingHistory || current.isSyncingSession || !current.hasMoreHistory) return
        val sessionId = current.activeSession?.id ?: return
        val oldestSeq = current.transcript.minOfOrNull { it.seq }
        viewModelScope.launch {
            _uiState.update { it.copy(isLoadingHistory = true) }
            repository.loadOlderHistory(oldestSeq, limit = OLDER_HISTORY_CHUNK)
                .onSuccess { page ->
                    if (_uiState.value.activeSession?.id != sessionId) return@onSuccess
                    _uiState.update { state ->
                        val merged = RcStateReducers.mergeTranscript(state.transcript, page.items)
                        state.copy(
                            isLoadingHistory = false,
                            transcript = merged,
                            hasMoreHistory = page.hasMore,
                        )
                    }
                    schedulePersistActiveSessionCache()
                }
                .onFailure { err ->
                    if (_uiState.value.activeSession?.id == sessionId) {
                        _uiState.update { it.copy(isLoadingHistory = false) }
                    }
                    showError(err.message ?: "Failed to load history.")
                }
        }
    }

    fun updateComposerText(text: String) {
        _uiState.update { it.copy(composerText = text) }
    }

    fun attachUri(uri: Uri) {
        viewModelScope.launch {
            val resolver = appContext.contentResolver
            val meta = withContext(Dispatchers.IO) { readUriContent(resolver, uri) }
                .getOrElse { err ->
                    setError(err.message ?: "Unable to read selected file.")
                    return@launch
                }
            val placeholder = PendingAttachmentUi(
                name = meta.name,
                mime = meta.mime,
                sizeBytes = meta.bytes.size.toLong(),
                isUploading = true,
            )
            _uiState.update { it.copy(pendingAttachments = it.pendingAttachments + placeholder) }

            repository.uploadFile(meta.name, meta.mime, meta.bytes)
                .onSuccess { uploaded ->
                    if (meta.mime.startsWith("image/") && meta.bytes.size <= MAX_INLINE_IMAGE_BYTES) {
                        attachedImages.add(RcAttachment(mime = meta.mime, bytes = meta.bytes, name = meta.name))
                    }
                    _uiState.update { current ->
                        current.copy(
                            pendingAttachments = current.pendingAttachments.map { item ->
                                if (item.name == meta.name && item.isUploading) {
                                    item.copy(uploadedHash = uploaded.hash, isUploading = false)
                                } else {
                                    item
                                }
                            },
                        )
                    }
                }
                .onFailure { err ->
                    _uiState.update { current ->
                        current.copy(
                            pendingAttachments = current.pendingAttachments.filterNot { it.name == meta.name && it.isUploading },
                        )
                    }
                    showError(err.message ?: "File upload failed.")
                }
        }
    }

    fun removePendingAttachment(index: Int) {
        _uiState.update { current ->
            val removed = current.pendingAttachments.getOrNull(index) ?: return@update current
            attachedImages.removeAll { it.name == removed.name }
            current.copy(
                pendingAttachments = current.pendingAttachments.filterIndexed { i, _ -> i != index },
            )
        }
    }

    fun sendMessage() {
        val state = _uiState.value
        if (state.pendingAttachments.any { it.isUploading }) {
            setError("Wait for file upload to finish before sending.")
            return
        }
        val baseText = state.composerText.trim()
        val uploadedNotes = state.pendingAttachments
            .filter { it.uploadedHash != null && !it.mime.startsWith("image/") }
            .joinToString("\n") { "[Uploaded file: ${it.name} (sha256:${it.uploadedHash!!.take(12)})]" }
        val composed = listOf(baseText, uploadedNotes).filter { it.isNotBlank() }.joinToString("\n\n")
        if (composed.isEmpty() && attachedImages.isEmpty()) return

        val imagesToSend = attachedImages.toList()
        viewModelScope.launch {
            _uiState.update { it.copy(composerText = "", errorBanner = null) }
            repository.sendMessage(composed, imagesToSend, messageId = null)
                .onSuccess {
                    attachedImages.clear()
                    _uiState.update { it.copy(pendingAttachments = emptyList()) }
                }
                .onFailure { err ->
                    _uiState.update {
                        it.copy(composerText = baseText)
                    }
                    showError(err.message ?: "Failed to send message.")
                }
        }
    }

    fun interrupt() {
        viewModelScope.launch {
            repository.interrupt()
                .onFailure { err -> setError(err.message ?: "Failed to interrupt turn.") }
        }
    }

    fun replyPermission(requestId: String, decision: RcPermissionDecision, reason: String?) {
        viewModelScope.launch {
            repository.replyPermission(requestId, decision, reason)
                .onFailure { err -> setError(err.message ?: "Failed to reply to permission request.") }
        }
    }

    fun replyQuestion(requestId: String, selected: List<Int>, freeText: String?, cancelled: Boolean) {
        val answer = RcQuestionAnswer(
            selected = selected.map { it.toUInt() },
            freeText = freeText?.trim()?.ifEmpty { null },
            cancelled = cancelled,
        )
        viewModelScope.launch {
            repository.replyQuestion(requestId, answer)
                .onFailure { err -> setError(err.message ?: "Failed to answer question.") }
        }
    }

    fun loadModelsAndAuth() {
        viewModelScope.launch {
            repository.listModels()
            repository.listAuth()
        }
    }

    fun refreshModels() {
        viewModelScope.launch {
            repository.refreshModels()
                .onFailure { err -> setError(err.message ?: "Failed to refresh models.") }
        }
    }

    fun setModel(provider: String, model: String) {
        viewModelScope.launch {
            repository.setModel(provider, model)
                .onSuccess {
                    _uiState.update { current ->
                        current.copy(
                            activeSession = current.activeSession?.copy(provider = provider, model = model),
                        )
                    }
                    schedulePersistActiveSessionCache()
                }
                .onFailure { err -> setError(err.message ?: "Failed to set model.") }
        }
    }

    fun setEffort(effort: String) {
        viewModelScope.launch {
            repository.setEffort(effort)
                .onSuccess {
                    _uiState.update { current ->
                        current.copy(activeSession = current.activeSession?.copy(effort = effort))
                    }
                    schedulePersistActiveSessionCache()
                }
                .onFailure { err -> setError(err.message ?: "Failed to set effort.") }
        }
    }

    fun setMode(mode: String) {
        viewModelScope.launch {
            repository.setMode(mode)
                .onSuccess {
                    _uiState.update { current ->
                        current.copy(activeSession = current.activeSession?.copy(mode = mode))
                    }
                    schedulePersistActiveSessionCache()
                }
                .onFailure { err -> setError(err.message ?: "Failed to set mode.") }
        }
    }

    fun setApiKey(provider: String, key: String, newAccount: Boolean) {
        val trimmed = key.trim()
        if (trimmed.isEmpty()) {
            setError("API key must not be empty.")
            return
        }
        viewModelScope.launch {
            repository.setApiKey(provider, trimmed, newAccount)
                .onSuccess {
                    showNotice("Updated credentials for $provider.")
                }
                .onFailure { err -> setError(err.message ?: "Failed to save API key.") }
        }
    }

    fun setShowTasksSheet(show: Boolean) {
        _uiState.update { it.copy(showTasksSheet = show) }
        if (show) {
            viewModelScope.launch { repository.listTasks() }
        }
    }

    fun setShowSettingsSheet(show: Boolean) {
        _uiState.update { it.copy(showSettingsSheet = show) }
        if (show) {
            loadModelsAndAuth()
        }
    }

    fun setShowModelPicker(show: Boolean) {
        _uiState.update { it.copy(showModelPicker = show) }
        if (show && _uiState.value.models.isEmpty()) {
            viewModelScope.launch { repository.listModels() }
        }
    }

    fun setShowModePicker(show: Boolean) {
        _uiState.update { it.copy(showModePicker = show) }
    }

    fun setShowEffortPicker(show: Boolean) {
        _uiState.update { it.copy(showEffortPicker = show) }
    }

    fun clearError() {
        errorDismissJob?.cancel()
        errorDismissJob = null
        _uiState.update { it.copy(errorBanner = null) }
    }

    fun clearNotice() {
        noticeDismissJob?.cancel()
        noticeDismissJob = null
        _uiState.update { it.copy(statusNotice = null) }
    }

    private fun setError(message: String) {
        showError(message)
    }

    private fun showError(message: String) {
        errorDismissJob?.cancel()
        _uiState.update { it.copy(errorBanner = message) }
        errorDismissJob = viewModelScope.launch {
            delay(TOAST_DURATION_MS)
            _uiState.update { if (it.errorBanner == message) it.copy(errorBanner = null) else it }
        }
    }

    private fun showNotice(message: String) {
        noticeDismissJob?.cancel()
        _uiState.update { it.copy(statusNotice = message) }
        noticeDismissJob = viewModelScope.launch {
            delay(TOAST_DURATION_MS)
            _uiState.update { if (it.statusNotice == message) it.copy(statusNotice = null) else it }
        }
    }

    private fun schedulePersistActiveSessionCache() {
        cacheSaveJob?.cancel()
        cacheSaveJob = viewModelScope.launch {
            delay(CACHE_SAVE_DEBOUNCE_MS)
            persistActiveSessionCacheNow()
        }
    }

    private fun persistActiveSessionCacheNow() {
        val state = _uiState.value
        val hostName = state.activeHostName ?: state.connection.hostName ?: return
        val session = state.activeSession ?: return
        if (state.transcript.isEmpty() && state.isSyncingSession) return
        val entry = SessionTranscriptCacheCodec.CachedSessionTranscript(
            sessionId = session.id,
            hostName = hostName,
            savedAtMs = System.currentTimeMillis(),
            hasMoreHistory = state.hasMoreHistory,
            meta = session,
            items = state.transcript,
        )
        viewModelScope.launch(Dispatchers.IO) {
            sessionCache.save(entry)
        }
    }

    override fun onCleared() {
        persistActiveSessionCacheNow()
        super.onCleared()
        repository.close()
    }

    private data class UriContent(
        val name: String,
        val mime: String,
        val bytes: ByteArray,
    )

    private fun readUriContent(resolver: ContentResolver, uri: Uri): Result<UriContent> = runCatching {
        val mime = resolver.getType(uri) ?: "application/octet-stream"
        var name = "attachment"
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) {
                val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (idx >= 0) {
                    name = cursor.getString(idx)?.takeIf { it.isNotBlank() } ?: name
                }
            }
        }
        val out = ByteArrayOutputStream()
        resolver.openInputStream(uri)?.use { input ->
            val buf = ByteArray(16 * 1024)
            var total = 0L
            while (true) {
                val read = input.read(buf)
                if (read <= 0) break
                total += read
                require(total <= MAX_PICKED_BYTES) { "File exceeds 25 MB limit." }
                out.write(buf, 0, read)
            }
        } ?: error("Cannot open selected URI.")
        UriContent(name = name, mime = mime, bytes = out.toByteArray())
    }

    companion object {
        private const val MAX_INLINE_IMAGE_BYTES = 2 * 1024 * 1024
        private const val MAX_PICKED_BYTES = 25L * 1024L * 1024L
        private const val TOAST_DURATION_MS = 1800L
        private const val INITIAL_HISTORY_CHUNK = 40u
        private const val OLDER_HISTORY_CHUNK = 40u
        private const val CACHE_SAVE_DEBOUNCE_MS = 1500L
    }
}
