package sh.pled.rc.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import sh.pled.rc.data.AppDestination
import sh.pled.rc.data.RcUiState
import sh.pled.rc.data.RcViewModel
import sh.pled.rc.data.SessionUiState
import sh.pled.rc.ui.components.PledFloatingToast
import sh.pled.rc.ui.components.PledPrimaryButton
import sh.pled.rc.ui.components.PledSidebarDrawer
import sh.pled.rc.ui.components.PledTextField
import sh.pled.rc.ui.screens.AppSettingsScreen
import sh.pled.rc.ui.screens.ChatScreen
import sh.pled.rc.ui.screens.CreateSessionSheet
import sh.pled.rc.ui.screens.EffortPickerSheet
import sh.pled.rc.ui.screens.HostsScreen
import sh.pled.rc.ui.screens.ModePickerSheet
import sh.pled.rc.ui.screens.ModelPickerSheet
import sh.pled.rc.ui.screens.PairScreen
import sh.pled.rc.ui.screens.SessionSettingsSheet
import sh.pled.rc.ui.screens.SessionsScreen
import sh.pled.rc.ui.screens.TasksSheet
import sh.pled.rc.ui.theme.PledRadii
import sh.pled.rc.ui.theme.PledTheme

@Composable
fun PledRcAppScreen(
    state: RcUiState,
    viewModel: RcViewModel,
) {
    val colors = PledTheme.colors
    val drawerState = rememberDrawerState(initialValue = DrawerValue.Closed)
    val scope = rememberCoroutineScope()

    var showCreateSessionSheet by remember { mutableStateOf(false) }
    var renameTarget by remember { mutableStateOf<SessionUiState?>(null) }
    var deleteTarget by remember { mutableStateOf<SessionUiState?>(null) }
    var postFirstFrame by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        withFrameNanos { }
        postFirstFrame = true
        viewModel.onFirstFrameRendered()
    }

    val openDrawer: () -> Unit = { scope.launch { drawerState.open() } }
    val closeDrawer: () -> Unit = { scope.launch { drawerState.close() } }
    val isIsolatedScreen = state.destination is AppDestination.Pair || state.destination is AppDestination.Settings

    BackHandler(enabled = drawerState.isOpen || state.destination !is AppDestination.Hosts) {
        if (drawerState.isOpen) {
            closeDrawer()
        } else {
            viewModel.navigateBack()
        }
    }

    Box(modifier = Modifier.fillMaxSize()) {
    ModalNavigationDrawer(
        drawerState = drawerState,
        gesturesEnabled = !isIsolatedScreen,
        scrimColor = if (colors.isDark) androidx.compose.ui.graphics.Color(0x99000000) else androidx.compose.ui.graphics.Color(0x47000000),
        drawerContent = {
            if (postFirstFrame || drawerState.isOpen || drawerState.targetValue == DrawerValue.Open) {
                PledSidebarDrawer(
                    hosts = state.hosts,
                    activeHostName = state.activeHostName,
                    activeHostDisplayName = state.activeHostDisplayName,
                    connection = state.connection,
                    sessions = state.sessions,
                    sessionStatuses = state.sessionStatuses,
                    openingSessionId = state.openingSessionId,
                    activeSessionId = state.activeSession?.id,
                    searchQuery = state.searchQuery,
                    isDarkTheme = state.isDarkTheme,
                    onSearchChange = viewModel::updateSearchQuery,
                    onToggleTheme = viewModel::toggleTheme,
                    onOpenAppSettings = {
                        closeDrawer()
                        viewModel.openAppSettings()
                    },
                    onConnectHost = { hostName ->
                        closeDrawer()
                        viewModel.connectHost(hostName)
                    },
                    onOpenHosts = {
                        closeDrawer()
                        viewModel.navigate(AppDestination.Hosts)
                    },
                    onPairHost = {
                        closeDrawer()
                        viewModel.navigate(AppDestination.Pair())
                    },
                    onNewSession = {
                        closeDrawer()
                        if (!viewModel.quickCreateSession()) {
                            showCreateSessionSheet = true
                        }
                    },
                    onNewSessionPickFolder = {
                        closeDrawer()
                        showCreateSessionSheet = true
                    },
                    onOpenSession = { id ->
                        closeDrawer()
                        viewModel.openSession(id)
                    },
                    onCloneSession = { id ->
                        closeDrawer()
                        viewModel.cloneSession(id, uptoItemSeq = null, exclusive = false, name = null, openAfter = true)
                    },
                    onRenameSession = { session ->
                        renameTarget = session
                    },
                    onArchiveSession = { id ->
                        viewModel.archiveSession(id, archived = true)
                    },
                    onDeleteSession = { session ->
                        deleteTarget = session
                    },
                    onClose = closeDrawer,
                )
            } else {
                Box(
                    modifier = Modifier
                        .width(292.dp)
                        .fillMaxHeight()
                        .background(colors.bgSide),
                )
            }
        },
    ) {
        when (val dest = state.destination) {
            AppDestination.Hosts -> HostsScreen(
                hosts = state.hosts,
                hostsLoaded = state.hostsLoaded,
                connection = state.connection,
                isDarkTheme = state.isDarkTheme,
                nativeUnavailableReason = state.nativeUnavailableReason,
                isBusy = state.isBusy,
                onOpenSidebar = openDrawer,
                onToggleTheme = viewModel::toggleTheme,
                onOpenAppSettings = viewModel::openAppSettings,
                onPairHost = { code -> viewModel.navigate(AppDestination.Pair(prefillCode = code)) },
                onScannedPairingUrl = { url -> viewModel.onDeepLink(url) },
                onConnectHost = viewModel::connectHost,
                onDisconnect = viewModel::disconnect,
                onOpenSessions = {
                    viewModel.navigate(AppDestination.Sessions)
                    viewModel.refreshSessions()
                },
                onRemoveHost = viewModel::removeHost,
                onRefresh = viewModel::refreshHosts,
            )

            is AppDestination.Pair -> PairScreen(
                prefillCode = dest.prefillCode,
                pendingDeepLink = state.pendingDeepLink,
                deviceName = state.deviceName,
                isBusy = state.isBusy,
                onBack = viewModel::navigateBack,
                onDeviceNameChange = viewModel::updateDeviceName,
                onConfirmPair = viewModel::pairHost,
                onClearPendingDeepLink = viewModel::dismissPendingDeepLink,
            )

            AppDestination.Sessions -> SessionsScreen(
                sessions = state.sessions,
                sessionStatuses = state.sessionStatuses,
                models = state.models,
                openingSessionId = state.openingSessionId,
                availableCwds = state.availableCwds,
                searchQuery = state.searchQuery,
                activeHostDisplayName = state.activeHostDisplayName,
                connection = state.connection,
                isRefreshing = state.isRefreshingSessions,
                onOpenSidebar = openDrawer,
                onOpenAppSettings = viewModel::openAppSettings,
                onSearchChange = viewModel::updateSearchQuery,
                onRefresh = viewModel::refreshSessions,
                onOpenSession = viewModel::openSession,
                onCreateSession = viewModel::createSession,
                onCloneSession = { id -> viewModel.cloneSession(id, uptoItemSeq = null, exclusive = false, name = null, openAfter = true) },
                onRenameSession = viewModel::renameSession,
                onArchiveSession = { id -> viewModel.archiveSession(id, archived = true) },
                onDeleteSession = viewModel::deleteSession,
            )

            is AppDestination.Chat -> ChatScreen(
                session = state.activeSession,
                connection = state.connection,
                transcript = state.transcript,
                hasMoreHistory = state.hasMoreHistory,
                isLoadingHistory = state.isLoadingHistory,
                isSyncingSession = state.isSyncingSession,
                pendingPermissions = state.pendingPermissions,
                pendingQuestions = state.pendingQuestions,
                runningTaskCount = state.runningTaskCount,
                turnActive = state.turnActive,
                composerText = state.composerText,
                pendingAttachments = state.pendingAttachments,
                models = state.models,
                authProviders = state.authProviders,
                onOpenSidebar = openDrawer,
                onLoadOlderHistory = viewModel::loadOlderHistory,
                onComposerChange = viewModel::updateComposerText,
                onSend = viewModel::sendMessage,
                onInterrupt = viewModel::interrupt,
                onAttachUri = viewModel::attachUri,
                onRemoveAttachment = viewModel::removePendingAttachment,
                onBranchFromHere = { item ->
                    val sessionId = state.activeSession?.id ?: return@ChatScreen
                    viewModel.cloneSession(sessionId, uptoItemSeq = item.seq, exclusive = false, name = null, openAfter = true)
                },
                onBranchBeforeAndEdit = viewModel::branchBeforeAndEdit,
                onPermissionReply = viewModel::replyPermission,
                onQuestionReply = viewModel::replyQuestion,
                onOpenTasks = { viewModel.setShowTasksSheet(true) },
                onOpenModePicker = { viewModel.setShowModePicker(true) },
                onOpenModelPicker = { viewModel.setShowModelPicker(true) },
                onOpenEffortPicker = { viewModel.setShowEffortPicker(true) },
                onOpenAppSettings = viewModel::openAppSettings,
            )

            AppDestination.Settings -> AppSettingsScreen(
                settings = state.visualSettings,
                autoConnectLastHost = state.autoConnectLastHost,
                deviceName = state.deviceName,
                authProviders = state.authProviders,
                onBack = viewModel::navigateBack,
                onSetDarkTheme = viewModel::setDarkTheme,
                onStepUiScale = viewModel::stepUiScale,
                onResetUiScale = { viewModel.setUiScale(sh.pled.rc.data.AppVisualSettings.DEFAULT_SCALE) },
                onStepFontScale = viewModel::stepFontScale,
                onResetFontScale = { viewModel.setFontScale(sh.pled.rc.data.AppVisualSettings.DEFAULT_SCALE) },
                onStepCodeFontScale = viewModel::stepCodeFontScale,
                onResetCodeFontScale = { viewModel.setCodeFontScale(sh.pled.rc.data.AppVisualSettings.DEFAULT_SCALE) },
                onSetDensity = viewModel::setDensity,
                onSetShowThinkingExpanded = viewModel::setShowThinkingExpanded,
                onSetWrapCodeLines = viewModel::setWrapCodeLines,
                onSetAutoConnectLastHost = viewModel::setAutoConnectLastHost,
                onDeviceNameChange = viewModel::updateDeviceName,
                onSaveApiKey = viewModel::setApiKey,
                onResetAll = viewModel::resetVisualSettings,
            )
        }
    }

    val toastMessage = state.errorBanner ?: state.statusNotice
    val toastIsError = state.errorBanner != null
    AnimatedVisibility(
        visible = toastMessage != null,
        enter = fadeIn() + slideInVertically { -it / 2 },
        exit = fadeOut() + slideOutVertically { -it / 2 },
        modifier = Modifier
            .align(Alignment.TopCenter)
            .statusBarsPadding()
            .padding(top = 52.dp, start = 16.dp, end = 16.dp),
    ) {
        if (toastMessage != null) {
            PledFloatingToast(
                message = toastMessage,
                isError = toastIsError,
                onDismiss = {
                    if (toastIsError) viewModel.clearError() else viewModel.clearNotice()
                },
            )
        }
    }
    }

    if (showCreateSessionSheet) {
        CreateSessionSheet(
            availableCwds = state.availableCwds,
            onDismiss = { showCreateSessionSheet = false },
            onCreate = { cwd ->
                viewModel.createSession(cwd)
                showCreateSessionSheet = false
            },
        )
    }

    renameTarget?.let { target ->
        var newName by remember(target.id) { mutableStateOf(target.name ?: target.title) }
        AlertDialog(
            onDismissRequest = { renameTarget = null },
            containerColor = colors.raised,
            shape = RoundedCornerShape(PledRadii.Lg),
            title = { Text("Rename session", color = colors.fgStrong) },
            text = {
                PledTextField(
                    value = newName,
                    onValueChange = { newName = it },
                    placeholder = "Session name",
                    singleLine = true,
                )
            },
            confirmButton = {
                PledPrimaryButton(
                    text = "Save",
                    compact = true,
                    height = 32.dp,
                    onClick = {
                        viewModel.renameSession(target.id, newName.trim().ifEmpty { null })
                        renameTarget = null
                    },
                )
            },
            dismissButton = {
                TextButton(onClick = { renameTarget = null }) {
                    Text("Cancel", color = colors.fgDim)
                }
            },
        )
    }

    deleteTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            containerColor = colors.raised,
            shape = RoundedCornerShape(PledRadii.Lg),
            title = { Text("Delete session?", color = colors.fgStrong) },
            text = {
                Text(
                    "Permanently delete \"${target.displayTitle}\" on the host?",
                    color = colors.fgDim,
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        viewModel.deleteSession(target.id)
                        deleteTarget = null
                    },
                ) { Text("Delete", color = colors.red) }
            },
            dismissButton = {
                TextButton(onClick = { deleteTarget = null }) {
                    Text("Cancel", color = colors.fgDim)
                }
            },
        )
    }

    if (state.showTasksSheet) {
        TasksSheet(
            tasks = state.tasks,
            onDismiss = { viewModel.setShowTasksSheet(false) },
        )
    }

    if (state.showModelPicker) {
        ModelPickerSheet(
            session = state.activeSession,
            models = state.models,
            onDismiss = { viewModel.setShowModelPicker(false) },
            onRefreshModels = viewModel::refreshModels,
            onSelectModel = viewModel::setModel,
        )
    }

    if (state.showModePicker) {
        ModePickerSheet(
            currentMode = state.activeSession?.mode ?: "build",
            onDismiss = { viewModel.setShowModePicker(false) },
            onSelectMode = viewModel::setMode,
        )
    }

    if (state.showEffortPicker) {
        val activeModel = state.models.firstOrNull {
            it.provider == state.activeSession?.provider && it.model == state.activeSession?.model
        }
        EffortPickerSheet(
            currentEffort = state.activeSession?.effort ?: "medium",
            efforts = activeModel?.supportedEfforts.orEmpty(),
            onDismiss = { viewModel.setShowEffortPicker(false) },
            onSelectEffort = viewModel::setEffort,
        )
    }

    if (state.showSettingsSheet) {
        SessionSettingsSheet(
            session = state.activeSession,
            models = state.models,
            authProviders = state.authProviders,
            isDarkTheme = state.isDarkTheme,
            onToggleTheme = viewModel::toggleTheme,
            onOpenAppSettings = viewModel::openAppSettings,
            onDismiss = { viewModel.setShowSettingsSheet(false) },
            onRefreshModels = viewModel::refreshModels,
            onSelectModel = viewModel::setModel,
            onSelectEffort = viewModel::setEffort,
            onSelectMode = viewModel::setMode,
            onSaveApiKey = viewModel::setApiKey,
        )
    }
}
