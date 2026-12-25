package sh.pled.rc.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import sh.pled.rc.data.ConnectionUiState
import sh.pled.rc.data.SessionStatusUi
import sh.pled.rc.data.SessionUiState
import sh.pled.rc.ui.components.EmptyStateCard
import sh.pled.rc.ui.components.PledBrailleSpinner
import sh.pled.rc.ui.components.PledChip
import sh.pled.rc.ui.components.PledIconButton
import sh.pled.rc.ui.components.PledIcons
import sh.pled.rc.ui.components.PledPrimaryButton
import sh.pled.rc.ui.components.PledSecondaryButton
import sh.pled.rc.ui.components.PledTextField
import sh.pled.rc.ui.components.PledTopBar
import sh.pled.rc.ui.components.formatRelativeAge
import sh.pled.rc.ui.theme.PledRadii
import sh.pled.rc.ui.theme.PledTheme

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SessionsScreen(
    sessions: List<SessionUiState>,
    sessionStatuses: Map<String, SessionStatusUi>,
    openingSessionId: String?,
    availableCwds: List<String>,
    searchQuery: String,
    activeHostDisplayName: String?,
    connection: ConnectionUiState,
    isRefreshing: Boolean,
    onOpenSidebar: () -> Unit,
    onOpenAppSettings: () -> Unit,
    onSearchChange: (String) -> Unit,
    onRefresh: () -> Unit,
    onOpenSession: (String) -> Unit,
    onCreateSession: (String) -> Unit,
    onCloneSession: (String) -> Unit,
    onRenameSession: (String, String?) -> Unit,
    onArchiveSession: (String) -> Unit,
    onDeleteSession: (String) -> Unit,
) {
    val colors = PledTheme.colors
    var showCreateSheet by remember { mutableStateOf(false) }
    var renameTarget by remember { mutableStateOf<SessionUiState?>(null) }
    var deleteTarget by remember { mutableStateOf<SessionUiState?>(null) }

    val pullRefreshState = rememberPullToRefreshState()

    val grouped = remember(sessions, sessionStatuses) {
        val withStatus = sessions.map { s ->
            val resolved = sessionStatuses[s.id] ?: s.status
            if (resolved == s.status) s else s.copy(status = resolved)
        }
        val active = withStatus
            .filter { it.status.isActive }
            .sortedWith(
                compareByDescending<SessionUiState> { it.status.sortPriority }
                    .thenByDescending { it.updatedAtMs },
            )
        val pinned = withStatus.filter { !it.status.isActive && it.pinned }
        val byProject = withStatus
            .filter { !it.status.isActive && !it.pinned }
            .groupBy { it.cwdBasename.ifBlank { "Sessions" } }
            .entries
            .toList()
        Triple(active, pinned, byProject)
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(colors.bg)
            .navigationBarsPadding(),
    ) {
        PledTopBar(
            title = "Sessions",
            project = activeHostDisplayName ?: connection.displayHostName ?: "pled",
            leadingIcon = PledIcons.SidebarLeft,
            leadingContentDescription = "Open sidebar",
            onLeadingClick = onOpenSidebar,
            actions = {
                PledSecondaryButton(
                    text = "New",
                    leadingIcon = PledIcons.Plus,
                    height = 28.dp,
                    compact = true,
                    onClick = { showCreateSheet = true },
                    modifier = Modifier.padding(end = 2.dp),
                )
                PledIconButton(
                    icon = PledIcons.Settings,
                    contentDescription = "Settings",
                    onClick = onOpenAppSettings,
                )
            },
        )

        PullToRefreshBox(
            isRefreshing = isRefreshing,
            onRefresh = onRefresh,
            state = pullRefreshState,
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
            indicator = {
                PullToRefreshDefaults.Indicator(
                    state = pullRefreshState,
                    isRefreshing = isRefreshing,
                    modifier = Modifier.align(Alignment.TopCenter),
                    containerColor = colors.raised,
                    color = colors.accent,
                )
            },
        ) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(horizontal = 14.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                PledTextField(
                    value = searchQuery,
                    onValueChange = onSearchChange,
                    placeholder = "Search sessions, branch, or path…",
                    minHeight = 34.dp,
                    leadingIcon = PledIcons.Search,
                    trailing = if (searchQuery.isNotEmpty()) {
                        {
                            PledIconButton(
                                icon = PledIcons.CloseX,
                                contentDescription = "Clear search",
                                onClick = { onSearchChange("") },
                                size = 22.dp,
                                iconSize = 13.dp,
                                tint = colors.fgFaint,
                            )
                        }
                    } else {
                        null
                    },
                )

                val isAutoConnecting = connection.kind == sh.pled.rc.data.ConnectionBadgeKind.CONNECTING
                if (sessions.isEmpty() && (isRefreshing || isAutoConnecting) && searchQuery.isBlank()) {
                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxWidth(),
                        contentAlignment = Alignment.Center,
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            PledBrailleSpinner(color = colors.fgDim, size = 13.dp)
                            Text(
                                text = if (isAutoConnecting) connection.label else "Loading sessions…",
                                fontSize = 12.5.sp,
                                color = colors.fgDim,
                            )
                        }
                    }
                } else if (sessions.isEmpty()) {
                    EmptyStateCard(
                        title = if (searchQuery.isBlank()) "No sessions yet" else "No matching sessions",
                        body = if (searchQuery.isBlank()) {
                            "Use New to start a session in an allowed workspace directory on the connected host."
                        } else {
                            "Try a different query or pull down to refresh."
                        },
                        modifier = Modifier.padding(top = 6.dp),
                    )
                } else {
                    val (active, pinned, byProject) = grouped
                    LazyColumn(
                        modifier = Modifier.fillMaxSize(),
                        contentPadding = PaddingValues(top = 2.dp, bottom = 24.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        if (active.isNotEmpty()) {
                            item(key = "hdr-active", contentType = "header") {
                                SessionGroupHeader(
                                    title = "Active · ${active.size}",
                                    pinned = false,
                                    isActive = true,
                                )
                            }
                            items(
                                items = active,
                                key = { "act-${it.id}" },
                                contentType = { "session" },
                            ) { session ->
                                SessionCard(
                                    session = session,
                                    status = session.status,
                                    opening = session.id == openingSessionId,
                                    onOpen = { onOpenSession(session.id) },
                                    onClone = { onCloneSession(session.id) },
                                    onRename = { renameTarget = session },
                                    onArchive = { onArchiveSession(session.id) },
                                    onDelete = { deleteTarget = session },
                                )
                            }
                        }

                        if (pinned.isNotEmpty()) {
                            item(key = "hdr-pinned", contentType = "header") {
                                SessionGroupHeader(title = "Pinned", pinned = true)
                            }
                            items(
                                items = pinned,
                                key = { "pin-${it.id}" },
                                contentType = { "session" },
                            ) { session ->
                                SessionCard(
                                    session = session,
                                    status = session.status,
                                    opening = session.id == openingSessionId,
                                    onOpen = { onOpenSession(session.id) },
                                    onClone = { onCloneSession(session.id) },
                                    onRename = { renameTarget = session },
                                    onArchive = { onArchiveSession(session.id) },
                                    onDelete = { deleteTarget = session },
                                )
                            }
                        }

                        byProject.forEach { (project, projectSessions) ->
                            item(key = "hdr-$project", contentType = "header") {
                                SessionGroupHeader(title = project, pinned = false)
                            }
                            items(
                                items = projectSessions,
                                key = { it.id },
                                contentType = { "session" },
                            ) { session ->
                                SessionCard(
                                    session = session,
                                    status = session.status,
                                    opening = session.id == openingSessionId,
                                    onOpen = { onOpenSession(session.id) },
                                    onClone = { onCloneSession(session.id) },
                                    onRename = { renameTarget = session },
                                    onArchive = { onArchiveSession(session.id) },
                                    onDelete = { deleteTarget = session },
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    if (showCreateSheet) {
        CreateSessionSheet(
            availableCwds = availableCwds,
            onDismiss = { showCreateSheet = false },
            onCreate = { cwd ->
                onCreateSession(cwd)
                showCreateSheet = false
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
                        onRenameSession(target.id, newName.trim().ifEmpty { null })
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
                        onDeleteSession(target.id)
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
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CreateSessionSheet(
    availableCwds: List<String>,
    onDismiss: () -> Unit,
    onCreate: (String) -> Unit,
) {
    val colors = PledTheme.colors
    var cwdInput by remember { mutableStateOf(availableCwds.firstOrNull().orEmpty()) }
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        containerColor = colors.raised,
        shape = RoundedCornerShape(topStart = PledRadii.Lg, topEnd = PledRadii.Lg),
        dragHandle = null,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 18.dp)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text("New session", style = MaterialTheme.typography.titleLarge, color = colors.fgStrong)
            if (availableCwds.isNotEmpty()) {
                Text("Recent workspaces", fontSize = 11.5.sp, color = colors.fgDim)
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    availableCwds.take(5).forEach { path ->
                        val selected = cwdInput == path
                        Surface(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable { cwdInput = path },
                            color = if (selected) colors.sel else colors.surface,
                            shape = RoundedCornerShape(PledRadii.Sm),
                            border = BorderStroke(1.dp, if (selected) colors.lineStrong else colors.line),
                        ) {
                            Row(
                                modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Icon(
                                    PledIcons.Folder,
                                    contentDescription = null,
                                    tint = colors.fgDim,
                                    modifier = Modifier.size(14.dp),
                                )
                                Text(
                                    text = path,
                                    fontSize = 12.sp,
                                    fontFamily = FontFamily.Monospace,
                                    color = if (selected) colors.fgStrong else colors.fg,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }
                }
            }
            Text("Allowed directory path on host", fontSize = 11.5.sp, color = colors.fgDim)
            PledTextField(
                value = cwdInput,
                onValueChange = { cwdInput = it },
                placeholder = "/home/user/project",
                monospace = true,
            )
            Spacer(Modifier.height(2.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
            ) {
                TextButton(onClick = onDismiss) {
                    Text("Cancel", color = colors.fgDim)
                }
                Spacer(Modifier.width(8.dp))
                PledPrimaryButton(
                    text = "Create",
                    height = 34.dp,
                    enabled = cwdInput.isNotBlank(),
                    onClick = { onCreate(cwdInput) },
                )
            }
        }
    }
}

@Composable
private fun SessionGroupHeader(
    title: String,
    pinned: Boolean,
    isActive: Boolean = false,
) {
    val colors = PledTheme.colors
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 6.dp, bottom = 2.dp, start = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (isActive) {
            Box(
                modifier = Modifier
                    .size(6.dp)
                    .clip(CircleShape)
                    .background(colors.accentText),
            )
        } else {
            Icon(
                imageVector = if (pinned) PledIcons.Pin else PledIcons.Folder,
                contentDescription = null,
                tint = colors.fgFaint,
                modifier = Modifier.size(13.dp),
            )
        }
        Text(
            text = title,
            fontSize = 12.sp,
            fontWeight = if (isActive) FontWeight.Medium else FontWeight.Normal,
            color = if (isActive) colors.fgStrong else colors.fgDim,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun SessionCard(
    session: SessionUiState,
    status: SessionStatusUi,
    opening: Boolean,
    onOpen: () -> Unit,
    onClone: () -> Unit,
    onRename: () -> Unit,
    onArchive: () -> Unit,
    onDelete: () -> Unit,
) {
    val colors = PledTheme.colors
    var menuExpanded by remember { mutableStateOf(false) }
    val age = remember(session.updatedAtMs) { formatRelativeAge(session.updatedAtMs) }

    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onOpen),
        color = colors.surface,
        shape = RoundedCornerShape(PledRadii.Md),
        border = BorderStroke(
            1.dp,
            when {
                status == SessionStatusUi.NEEDS_INPUT -> colors.yellow.copy(alpha = 0.45f)
                status == SessionStatusUi.WORKING -> colors.accentLine
                else -> colors.line
            },
        ),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = 12.dp, top = 9.dp, bottom = 9.dp, end = 4.dp),
            verticalAlignment = Alignment.Top,
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (opening || status == SessionStatusUi.WORKING) {
                        PledBrailleSpinner(color = colors.accentText, size = 12.dp)
                    } else if (status == SessionStatusUi.NEEDS_INPUT) {
                        Box(
                            modifier = Modifier
                                .size(6.dp)
                                .clip(CircleShape)
                                .background(colors.yellow),
                        )
                    }
                    Text(
                        text = session.displayTitle,
                        fontSize = 13.5.sp,
                        color = colors.fgStrong,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                    when {
                        opening -> {
                            Text(
                                text = "opening",
                                fontSize = 10.5.sp,
                                fontFamily = FontFamily.Monospace,
                                color = colors.accentText,
                            )
                        }
                        status == SessionStatusUi.NEEDS_INPUT -> {
                            Text(
                                text = "needs you",
                                fontSize = 10.5.sp,
                                fontFamily = FontFamily.Monospace,
                                color = colors.yellow,
                            )
                        }
                        status == SessionStatusUi.WORKING -> {
                            Text(
                                text = "working",
                                fontSize = 10.5.sp,
                                fontFamily = FontFamily.Monospace,
                                color = colors.accentText,
                            )
                        }
                        age.isNotEmpty() -> {
                            Text(
                                text = age,
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                color = colors.fgFaint,
                            )
                        }
                    }
                }

                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    session.gitBranch?.takeIf { it.isNotBlank() }?.let { branch ->
                        val suffix = if (session.gitDirty == true) "*" else ""
                        Text(
                            text = "$branch$suffix",
                            fontSize = 11.sp,
                            fontFamily = FontFamily.Monospace,
                            color = if (session.gitDirty == true) colors.yellow else colors.green,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Text(
                        text = "${session.model} · ${session.mode} · ${session.effort}",
                        fontSize = 11.sp,
                        fontFamily = FontFamily.Monospace,
                        color = colors.fgFaint,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }

                session.lineageLabel?.let { lineage ->
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Icon(
                            imageVector = PledIcons.Branch,
                            contentDescription = null,
                            tint = colors.fgFaint,
                            modifier = Modifier.size(11.dp),
                        )
                        PledChip(
                            text = lineage,
                            fg = colors.fgDim,
                            bg = colors.bgSide,
                            border = colors.line,
                            monospace = true,
                        )
                    }
                }
            }

            Box {
                PledIconButton(
                    icon = PledIcons.MoreHoriz,
                    contentDescription = "Session options",
                    onClick = { menuExpanded = true },
                    size = 28.dp,
                    iconSize = 15.dp,
                    tint = colors.fgFaint,
                )
                DropdownMenu(
                    expanded = menuExpanded,
                    onDismissRequest = { menuExpanded = false },
                    containerColor = colors.raised,
                    shape = RoundedCornerShape(PledRadii.Md),
                ) {
                    DropdownMenuItem(
                        text = { Text("Clone", color = colors.fg, fontSize = 13.sp) },
                        onClick = {
                            menuExpanded = false
                            onClone()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text("Rename", color = colors.fg, fontSize = 13.sp) },
                        onClick = {
                            menuExpanded = false
                            onRename()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text("Archive", color = colors.fg, fontSize = 13.sp) },
                        onClick = {
                            menuExpanded = false
                            onArchive()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text("Delete", color = colors.red, fontSize = 13.sp) },
                        onClick = {
                            menuExpanded = false
                            onDelete()
                        },
                    )
                }
            }
        }
    }
}
