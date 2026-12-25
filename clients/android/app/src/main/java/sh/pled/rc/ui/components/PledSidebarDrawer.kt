package sh.pled.rc.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import sh.pled.rc.data.ConnectionBadgeKind
import sh.pled.rc.data.ConnectionUiState
import sh.pled.rc.data.HostUiState
import sh.pled.rc.data.SessionStatusUi
import sh.pled.rc.data.SessionUiState
import sh.pled.rc.ui.theme.PledRadii
import sh.pled.rc.ui.theme.PledTheme

/**
 * Left slide-over navigation drawer mirroring `crates/pled-harness-gui/src/shell/sidebar.rs`
 * and `sidebar_rows.rs`: `bgSide` (`#121212`), `1dp` right `line` border, action rows,
 * project-grouped session rows, and pinned status + theme footer.
 */
@Composable
fun PledSidebarDrawer(
    hosts: List<HostUiState>,
    activeHostName: String?,
    activeHostDisplayName: String?,
    connection: ConnectionUiState,
    sessions: List<SessionUiState>,
    sessionStatuses: Map<String, SessionStatusUi>,
    openingSessionId: String?,
    activeSessionId: String?,
    searchQuery: String,
    isDarkTheme: Boolean,
    onSearchChange: (String) -> Unit,
    onToggleTheme: () -> Unit,
    onOpenAppSettings: () -> Unit,
    onConnectHost: (String) -> Unit,
    onOpenHosts: () -> Unit,
    onPairHost: () -> Unit,
    onNewSession: () -> Unit,
    onNewSessionPickFolder: () -> Unit,
    onOpenSession: (String) -> Unit,
    onCloneSession: (String) -> Unit,
    onRenameSession: (SessionUiState) -> Unit,
    onArchiveSession: (String) -> Unit,
    onDeleteSession: (SessionUiState) -> Unit,
    onClose: () -> Unit,
) {
    val colors = PledTheme.colors
    var hostsExpanded by remember { mutableStateOf(false) }

    val (activeSessions, pinnedSessions, groupedProjects) = remember(sessions, sessionStatuses) {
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
        val projects = withStatus
            .filter { !it.status.isActive && !it.pinned }
            .groupBy { it.cwdBasename.ifBlank { "Sessions" } }
            .entries
            .toList()
        Triple(active, pinned, projects)
    }

    Row(
        modifier = Modifier
            .width(292.dp)
            .fillMaxHeight()
            .background(colors.bgSide),
    ) {
        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxHeight()
                .statusBarsPadding()
                .navigationBarsPadding(),
        ) {
            // Host selector bar
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(46.dp)
                    .clickable { hostsExpanded = !hostsExpanded }
                    .padding(horizontal = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                PledMark(size = 20.dp)
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = activeHostDisplayName?.takeIf { it.isNotBlank() } ?: "pled",
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium,
                        color = colors.fgStrong,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        text = when (connection.kind) {
                            ConnectionBadgeKind.CONNECTED -> connection.daemonVersion?.let { "v$it" } ?: "connected"
                            ConnectionBadgeKind.CONNECTING -> "connecting"
                            ConnectionBadgeKind.RECONNECTING -> "reconnecting"
                            ConnectionBadgeKind.DISCONNECTED -> if (hosts.isEmpty()) "no host paired" else "disconnected"
                        },
                        fontSize = 10.5.sp,
                        fontFamily = FontFamily.Monospace,
                        color = colors.fgFaint,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Icon(
                    imageVector = if (hostsExpanded) PledIcons.ChevronDown else PledIcons.ChevronRight,
                    contentDescription = "Switch host",
                    tint = colors.fgFaint,
                    modifier = Modifier.size(14.dp),
                )
                PledIconButton(
                    icon = PledIcons.CloseX,
                    contentDescription = "Close sidebar",
                    onClick = onClose,
                    size = 26.dp,
                    iconSize = 14.dp,
                )
            }

            if (hostsExpanded) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(colors.surface)
                        .border(1.dp, colors.line)
                        .padding(vertical = 4.dp),
                ) {
                    hosts.forEach { host ->
                        val isActiveHost = connection.hostName == host.name || activeHostName == host.name
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(32.dp)
                                .background(if (isActiveHost) colors.sel else Color.Transparent)
                                .clickable {
                                    hostsExpanded = false
                                    onConnectHost(host.name)
                                }
                                .padding(horizontal = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(6.dp)
                                    .clip(CircleShape)
                                    .background(
                                        if (connection.kind == ConnectionBadgeKind.CONNECTED && connection.hostName == host.name) {
                                            colors.green
                                        } else {
                                            colors.lineStrong
                                        },
                                    ),
                            )
                            Text(
                                text = host.displayName,
                                fontSize = 12.5.sp,
                                color = if (isActiveHost) colors.fgStrong else colors.fg,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f),
                            )
                            host.secondaryMachineLabel?.let { machine ->
                                Text(
                                    text = machine,
                                    fontSize = 10.sp,
                                    fontFamily = FontFamily.Monospace,
                                    color = colors.fgFaint,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            Text(
                                text = if (host.isLoopbackTcp) "tcp" else "wss",
                                fontSize = 10.sp,
                                fontFamily = FontFamily.Monospace,
                                color = colors.fgFaint,
                            )
                        }
                    }
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(32.dp)
                            .clickable {
                                hostsExpanded = false
                                onPairHost()
                            }
                            .padding(horizontal = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Icon(PledIcons.Plus, contentDescription = null, tint = colors.fgDim, modifier = Modifier.size(14.dp))
                        Text("Pair host", fontSize = 12.5.sp, color = colors.fgDim)
                    }
                }
            } else {
                HorizontalDivider(thickness = 1.dp, color = colors.line)
            }

            // Action rows + inline search (desktop sidebar layout)
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 8.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                val canCreateSession = connection.kind == ConnectionBadgeKind.CONNECTED ||
                    (activeHostName != null && sessions.isNotEmpty())
                if (canCreateSession) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        Box(modifier = Modifier.weight(1f)) {
                            SidebarActionRow(
                                icon = PledIcons.Plus,
                                label = "New session",
                                onClick = onNewSession,
                            )
                        }
                        PledIconButton(
                            icon = PledIcons.Folder,
                            contentDescription = "New session in folder",
                            onClick = onNewSessionPickFolder,
                            size = 30.dp,
                            iconSize = 15.dp,
                            tint = colors.fgDim,
                        )
                    }
                } else {
                    SidebarActionRow(
                        icon = PledIcons.Plus,
                        label = "Pair host",
                        onClick = onPairHost,
                    )
                }
                SidebarActionRow(
                    icon = PledIcons.Host,
                    label = "Hosts",
                    trailing = if (hosts.isNotEmpty()) "${hosts.size}" else null,
                    onClick = onOpenHosts,
                )
                if (sessions.isNotEmpty() || searchQuery.isNotEmpty()) {
                    PledTextField(
                        value = searchQuery,
                        onValueChange = onSearchChange,
                        placeholder = "Find session…",
                        minHeight = 32.dp,
                        leadingIcon = PledIcons.Search,
                        trailing = if (searchQuery.isNotEmpty()) {
                            {
                                Icon(
                                    imageVector = PledIcons.CloseX,
                                    contentDescription = "Clear search",
                                    tint = colors.fgFaint,
                                    modifier = Modifier
                                        .size(13.dp)
                                        .clickable { onSearchChange("") },
                                )
                            }
                        } else {
                            null
                        },
                    )
                }
            }

            // Grouped sessions list
            LazyColumn(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .padding(horizontal = 8.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                if (activeSessions.isNotEmpty()) {
                    item(key = "group-active", contentType = "header") {
                        SidebarGroupHeader(
                            title = "Active · ${activeSessions.size}",
                            pinned = false,
                            isActive = true,
                        )
                    }
                    items(
                        items = activeSessions,
                        key = { "active-${it.id}" },
                        contentType = { "session" },
                    ) { session ->
                        SidebarSessionRow(
                            session = session,
                            status = session.status,
                            opening = session.id == openingSessionId,
                            active = session.id == activeSessionId,
                            onOpen = { onOpenSession(session.id) },
                            onClone = { onCloneSession(session.id) },
                            onRename = { onRenameSession(session) },
                            onArchive = { onArchiveSession(session.id) },
                            onDelete = { onDeleteSession(session) },
                        )
                    }
                    item(key = "spacer-active", contentType = "spacer") { Spacer(Modifier.height(8.dp)) }
                }

                if (pinnedSessions.isNotEmpty()) {
                    item(key = "group-pinned", contentType = "header") {
                        SidebarGroupHeader(title = "Pinned", pinned = true)
                    }
                    items(
                        items = pinnedSessions,
                        key = { "pin-${it.id}" },
                        contentType = { "session" },
                    ) { session ->
                        SidebarSessionRow(
                            session = session,
                            status = session.status,
                            opening = session.id == openingSessionId,
                            active = session.id == activeSessionId,
                            onOpen = { onOpenSession(session.id) },
                            onClone = { onCloneSession(session.id) },
                            onRename = { onRenameSession(session) },
                            onArchive = { onArchiveSession(session.id) },
                            onDelete = { onDeleteSession(session) },
                        )
                    }
                    item(key = "spacer-pinned", contentType = "spacer") { Spacer(Modifier.height(8.dp)) }
                }

                if (activeSessions.isEmpty() && groupedProjects.isEmpty() && pinnedSessions.isEmpty()) {
                    item(key = "sidebar-empty", contentType = "empty") {
                        Text(
                            text = if (connection.kind == ConnectionBadgeKind.CONNECTED) {
                                "No sessions yet."
                            } else {
                                "Connect to a host to browse sessions."
                            },
                            fontSize = 12.sp,
                            color = colors.fgFaint,
                            modifier = Modifier.padding(horizontal = 8.dp, vertical = 12.dp),
                        )
                    }
                } else {
                    groupedProjects.forEach { (project, projectSessions) ->
                        item(key = "group-$project", contentType = "header") {
                            SidebarGroupHeader(title = project, pinned = false)
                        }
                        items(
                            items = projectSessions,
                            key = { it.id },
                            contentType = { "session" },
                        ) { session ->
                            SidebarSessionRow(
                                session = session,
                                status = session.status,
                                opening = session.id == openingSessionId,
                                active = session.id == activeSessionId,
                                onOpen = { onOpenSession(session.id) },
                                onClone = { onCloneSession(session.id) },
                                onRename = { onRenameSession(session) },
                                onArchive = { onArchiveSession(session.id) },
                                onDelete = { onDeleteSession(session) },
                            )
                        }
                        item(key = "spacer-$project", contentType = "spacer") { Spacer(Modifier.height(8.dp)) }
                    }
                }
            }

            // Footer matching sidebar.rs (36-44dp bar, status dot, mono label, theme toggle)
            HorizontalDivider(thickness = 1.dp, color = colors.line)
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(42.dp)
                    .padding(start = 12.dp, end = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                ConnectionStatusDot(kind = connection.kind, size = 7.dp)
                Text(
                    text = connection.label,
                    fontSize = 11.sp,
                    fontFamily = FontFamily.Monospace,
                    color = colors.fgDim,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                PledIconButton(
                    icon = if (isDarkTheme) PledIcons.Sun else PledIcons.Moon,
                    contentDescription = if (isDarkTheme) "Switch to light theme" else "Switch to dark theme",
                    onClick = onToggleTheme,
                    size = 28.dp,
                    iconSize = 15.dp,
                )
                PledIconButton(
                    icon = PledIcons.Settings,
                    contentDescription = "Settings",
                    onClick = onOpenAppSettings,
                    size = 28.dp,
                    iconSize = 15.dp,
                )
            }
        }

        // Right 1dp hairline border separating sidebar from main pane
        Box(
            modifier = Modifier
                .width(1.dp)
                .fillMaxHeight()
                .background(colors.line),
        )
    }
}

@Composable
private fun SidebarActionRow(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    label: String,
    trailing: String? = null,
    onClick: () -> Unit,
) {
    val colors = PledTheme.colors
    val shape = RoundedCornerShape(PledRadii.Sm)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(34.dp)
            .clip(shape)
            .clickable(onClick = onClick)
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            imageVector = icon,
            contentDescription = null,
            tint = colors.fg,
            modifier = Modifier.size(15.dp),
        )
        Text(
            text = label,
            fontSize = 13.sp,
            color = colors.fg,
            modifier = Modifier.weight(1f),
        )
        if (trailing != null) {
            Text(
                text = trailing,
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgFaint,
            )
        }
    }
}

@Composable
private fun SidebarGroupHeader(
    title: String,
    pinned: Boolean,
    isActive: Boolean = false,
) {
    val colors = PledTheme.colors
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(26.dp)
            .padding(horizontal = 8.dp),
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
                tint = colors.fgDim,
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
private fun SidebarSessionRow(
    session: SessionUiState,
    status: SessionStatusUi,
    opening: Boolean,
    active: Boolean,
    onOpen: () -> Unit,
    onClone: () -> Unit,
    onRename: () -> Unit,
    onArchive: () -> Unit,
    onDelete: () -> Unit,
) {
    val colors = PledTheme.colors
    var menuExpanded by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(PledRadii.Sm)
    val age = remember(session.updatedAtMs) { formatRelativeAge(session.updatedAtMs) }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(34.dp)
            .clip(shape)
            .background(if (active) colors.sel else Color.Transparent)
            .clickable(onClick = onOpen)
            .padding(start = 8.dp, end = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            modifier = Modifier.width(12.dp),
            contentAlignment = Alignment.Center,
        ) {
            when {
                opening || status == SessionStatusUi.WORKING -> {
                    PledBrailleSpinner(color = colors.accentText, size = 12.dp)
                }
                status == SessionStatusUi.NEEDS_INPUT -> {
                    Box(
                        modifier = Modifier
                            .size(6.dp)
                            .clip(CircleShape)
                            .background(colors.yellow),
                    )
                }
                else -> {
                    Box(
                        modifier = Modifier
                            .size(5.dp)
                            .clip(CircleShape)
                            .background(if (active) colors.accentText else colors.lineStrong),
                    )
                }
            }
        }
        if (session.hasLineage) {
            Icon(
                imageVector = PledIcons.Branch,
                contentDescription = session.lineageLabel,
                tint = colors.fgFaint,
                modifier = Modifier.size(12.dp),
            )
        }
        Text(
            text = session.displayTitle,
            fontSize = 13.sp,
            color = if (active || status.isActive) colors.fgStrong else colors.fg,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (status == SessionStatusUi.NEEDS_INPUT) {
            Text(
                text = "needs you",
                fontSize = 10.5.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.yellow,
            )
        } else if (age.isNotEmpty()) {
            Text(
                text = age,
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgFaint,
            )
        }
        Box {
            PledIconButton(
                icon = PledIcons.MoreHoriz,
                contentDescription = "Session options",
                onClick = { menuExpanded = true },
                size = 24.dp,
                iconSize = 14.dp,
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
