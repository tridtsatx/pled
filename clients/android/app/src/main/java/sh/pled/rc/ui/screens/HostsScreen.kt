package sh.pled.rc.ui.screens

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import sh.pled.rc.QrScanActivity
import sh.pled.rc.data.ConnectionBadgeKind
import sh.pled.rc.data.ConnectionUiState
import sh.pled.rc.data.HostUiState
import sh.pled.rc.ui.components.ConnectionStatusDot
import sh.pled.rc.ui.components.EndpointKindBadge
import sh.pled.rc.ui.components.NoticeBanner
import sh.pled.rc.ui.components.PledChip
import sh.pled.rc.ui.components.PledIconButton
import sh.pled.rc.ui.components.PledIcons
import sh.pled.rc.ui.components.PledMark
import sh.pled.rc.ui.components.PledPrimaryButton
import sh.pled.rc.ui.components.PledSecondaryButton
import sh.pled.rc.ui.components.PledTopBar
import sh.pled.rc.ui.theme.PledRadii
import sh.pled.rc.ui.theme.PledTheme

@Composable
fun HostsScreen(
    hosts: List<HostUiState>,
    hostsLoaded: Boolean,
    connection: ConnectionUiState,
    isDarkTheme: Boolean,
    nativeUnavailableReason: String?,
    isBusy: Boolean,
    onOpenSidebar: () -> Unit,
    onToggleTheme: () -> Unit,
    onOpenAppSettings: () -> Unit,
    onPairHost: (prefillCode: String?) -> Unit,
    onScannedPairingUrl: (String) -> Unit,
    onConnectHost: (String) -> Unit,
    onDisconnect: () -> Unit,
    onOpenSessions: () -> Unit,
    onRemoveHost: (String) -> Unit,
    onRefresh: () -> Unit,
) {
    val colors = PledTheme.colors
    var pendingRemove by remember { mutableStateOf<HostUiState?>(null) }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(colors.bg)
            .navigationBarsPadding(),
    ) {
        PledTopBar(
            title = if (hosts.isEmpty() && hostsLoaded) "pled" else "Hosts",
            project = if (hosts.isEmpty() && hostsLoaded) null else "pled",
            leadingIcon = PledIcons.SidebarLeft,
            leadingContentDescription = "Open sidebar",
            onLeadingClick = onOpenSidebar,
            actions = {
                if (hosts.isNotEmpty()) {
                    PledIconButton(
                        icon = PledIcons.Refresh,
                        contentDescription = "Refresh hosts",
                        onClick = onRefresh,
                    )
                    PledSecondaryButton(
                        text = "Pair",
                        leadingIcon = PledIcons.Plus,
                        height = 28.dp,
                        compact = true,
                        onClick = { onPairHost(null) },
                        modifier = Modifier.padding(horizontal = 4.dp),
                    )
                }
                PledIconButton(
                    icon = if (isDarkTheme) PledIcons.Sun else PledIcons.Moon,
                    contentDescription = if (isDarkTheme) "Switch to light theme" else "Switch to dark theme",
                    onClick = onToggleTheme,
                )
                PledIconButton(
                    icon = PledIcons.Settings,
                    contentDescription = "Settings",
                    onClick = onOpenAppSettings,
                )
            },
        )

        if (isBusy) {
            LinearProgressIndicator(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(2.dp),
                color = colors.accent,
                trackColor = colors.line,
            )
        }

        if (nativeUnavailableReason != null) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp)
                    .padding(top = 12.dp),
            ) {
                NoticeBanner(message = nativeUnavailableReason, isWarning = true)
            }
        }

        if (hosts.isEmpty() && !hostsLoaded) {
            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth(),
            )
        } else if (hosts.isEmpty()) {
            HostsEmptyWelcome(
                onPairHost = onPairHost,
                onScannedPairingUrl = onScannedPairingUrl,
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth(),
            )
        } else {
            LazyColumn(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth(),
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                item(key = "hosts-section-header") {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(bottom = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Text(
                            text = "Paired hosts",
                            fontSize = 12.sp,
                            color = colors.fgDim,
                        )
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            ConnectionStatusDot(kind = connection.kind, size = 6.dp)
                            Text(
                                text = connection.label,
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                color = colors.fgFaint,
                            )
                        }
                    }
                }

                items(hosts, key = { it.name }) { host ->
                    val isConnectedHost =
                        connection.kind == ConnectionBadgeKind.CONNECTED &&
                            connection.hostName == host.name
                    HostCard(
                        host = host,
                        isConnected = isConnectedHost,
                        onConnect = { onConnectHost(host.name) },
                        onDisconnect = onDisconnect,
                        onOpenSessions = onOpenSessions,
                        onRemove = { pendingRemove = host },
                    )
                }
            }
        }

        // Bottom hairline status bar mirroring sidebar footer
        HorizontalDivider(thickness = 1.dp, color = colors.line)
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(34.dp)
                .background(colors.bgSide)
                .padding(horizontal = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(7.dp),
        ) {
            ConnectionStatusDot(kind = connection.kind, size = 6.dp)
            Text(
                text = connection.label,
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgFaint,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
        }
    }

    pendingRemove?.let { target ->
        AlertDialog(
            onDismissRequest = { pendingRemove = null },
            containerColor = colors.raised,
            shape = RoundedCornerShape(PledRadii.Lg),
            title = { Text("Remove host?", color = colors.fgStrong) },
            text = {
                Text(
                    "Remove paired identity for ${target.displayName}. You will need a new pairing code to reconnect.",
                    color = colors.fgDim,
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        onRemoveHost(target.name)
                        pendingRemove = null
                    },
                ) {
                    Text("Remove", color = colors.red)
                }
            },
            dismissButton = {
                TextButton(onClick = { pendingRemove = null }) {
                    Text("Cancel", color = colors.fgDim)
                }
            },
        )
    }
}

@Composable
private fun HostsEmptyWelcome(
    onPairHost: (prefillCode: String?) -> Unit,
    onScannedPairingUrl: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = PledTheme.colors
    val qrLauncher = rememberLauncherForActivityResult(ScanContract()) { result ->
        val scanned = result.contents?.trim().orEmpty()
        if (scanned.isNotEmpty()) {
            // Security invariant: routes through ViewModel validation + confirmation sheet; never auto-pairs.
            onScannedPairingUrl(scanned)
        }
    }
    val launchQrScan: () -> Unit = {
        val options = ScanOptions().apply {
            setCaptureActivity(QrScanActivity::class.java)
            setDesiredBarcodeFormats(ScanOptions.QR_CODE)
            setPrompt("Scan Pled Harness pairing QR")
            setBeepEnabled(false)
            setOrientationLocked(true)
        }
        qrLauncher.launch(options)
    }

    // Calm Pled Harness welcome screen — composed only when hosts are confirmed empty.
    Column(
        modifier = modifier
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 24.dp, vertical = 32.dp),
        verticalArrangement = Arrangement.Center,
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            PledMark(size = 40.dp)
            Column {
                Text(
                    text = "Pled Remote",
                    fontSize = 20.sp,
                    lineHeight = 24.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.fgStrong,
                )
                Text(
                    text = "Encrypted control for Pled Harness.",
                    fontSize = 13.sp,
                    color = colors.fgDim,
                )
            }
        }

        Spacer(Modifier.height(24.dp))

        Surface(
            modifier = Modifier.fillMaxWidth(),
            color = colors.surface,
            shape = RoundedCornerShape(PledRadii.Md),
            border = BorderStroke(1.dp, colors.line),
        ) {
            Column(
                modifier = Modifier.padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    text = "Pair a host to start",
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    color = colors.fgStrong,
                )
                Text(
                    text = "Connect to a workstation over wss:// relay or a local on-device daemon over tcp://127.0.0.1.",
                    fontSize = 12.5.sp,
                    lineHeight = 18.sp,
                    color = colors.fgDim,
                )
                Spacer(Modifier.height(2.dp))
                PledPrimaryButton(
                    text = "Scan pairing QR",
                    leadingIcon = PledIcons.QrScan,
                    onClick = launchQrScan,
                    modifier = Modifier.fillMaxWidth(),
                )
                PledSecondaryButton(
                    text = "Enter pairing code",
                    onClick = { onPairHost(null) },
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }

        Spacer(Modifier.height(14.dp))

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(PledRadii.Md))
                .background(colors.bgSide)
                .border(1.dp, colors.line, RoundedCornerShape(PledRadii.Md))
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(
                text = "$ pled remote pair",
                fontSize = 12.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgStrong,
            )
            Text(
                text = "Add --local for loopback daemon pairing.",
                fontSize = 11.5.sp,
                color = colors.fgFaint,
            )
        }
    }
}

@Composable
private fun HostCard(
    host: HostUiState,
    isConnected: Boolean,
    onConnect: () -> Unit,
    onDisconnect: () -> Unit,
    onOpenSessions: () -> Unit,
    onRemove: () -> Unit,
) {
    val colors = PledTheme.colors
    Surface(
        modifier = Modifier.fillMaxWidth(),
        color = colors.surface,
        shape = RoundedCornerShape(PledRadii.Md),
        border = BorderStroke(1.dp, if (isConnected) colors.lineStrong else colors.line),
    ) {
        Column(modifier = Modifier.padding(12.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                ConnectionStatusDot(
                    kind = if (isConnected) ConnectionBadgeKind.CONNECTED else ConnectionBadgeKind.DISCONNECTED,
                    size = 7.dp,
                )
                Text(
                    text = host.displayName,
                    style = MaterialTheme.typography.titleMedium,
                    color = colors.fgStrong,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                host.secondaryMachineLabel?.let { machine ->
                    Text(
                        text = machine,
                        fontSize = 10.5.sp,
                        fontFamily = FontFamily.Monospace,
                        color = colors.fgFaint,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (host.isActive && !isConnected) {
                    PledChip(text = "active", fg = colors.fgDim, bg = colors.surface2, border = colors.line)
                }
                EndpointKindBadge(
                    label = host.endpointLabel,
                    isLoopback = host.isLoopbackTcp || host.relayUrl.startsWith("ws://"),
                )
            }

            Spacer(Modifier.height(6.dp))
            Text(
                text = host.relayUrl,
                fontSize = 11.5.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgDim,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = "room ${host.shortRoomId} · ${host.deviceName}",
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgFaint,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )

            Spacer(Modifier.height(10.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (isConnected) {
                    PledPrimaryButton(
                        text = "Sessions",
                        height = 30.dp,
                        compact = true,
                        onClick = onOpenSessions,
                    )
                    PledSecondaryButton(
                        text = "Disconnect",
                        height = 30.dp,
                        compact = true,
                        onClick = onDisconnect,
                    )
                } else {
                    PledPrimaryButton(
                        text = "Connect",
                        height = 30.dp,
                        compact = true,
                        onClick = onConnect,
                    )
                }
                Spacer(Modifier.weight(1f))
                PledIconButton(
                    icon = PledIcons.Trash,
                    contentDescription = "Remove ${host.displayName}",
                    onClick = onRemove,
                    size = 28.dp,
                    iconSize = 15.dp,
                    tint = colors.fgFaint,
                )
            }
        }
    }
}
