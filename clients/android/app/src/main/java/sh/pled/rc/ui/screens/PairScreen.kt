package sh.pled.rc.ui.screens

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import sh.pled.rc.QrScanActivity
import sh.pled.rc.data.DeepLinkParser
import sh.pled.rc.ui.components.EndpointKindBadge
import sh.pled.rc.ui.components.ErrorBanner
import sh.pled.rc.ui.components.PledIcons
import sh.pled.rc.ui.components.PledPrimaryButton
import sh.pled.rc.ui.components.PledSecondaryButton
import sh.pled.rc.ui.components.PledTextField
import sh.pled.rc.ui.components.PledTopBar
import sh.pled.rc.ui.theme.PledRadii
import sh.pled.rc.ui.theme.PledTheme
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter

/**
 * Pairing screen (`FLAG_SECURE` enforced by `MainActivity`).
 * Deep links and QR scans only pre-fill the confirmation bottom sheet; pairing is never automatic.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PairScreen(
    prefillCode: String?,
    pendingDeepLink: DeepLinkParser.ParsedPairing?,
    deviceName: String,
    isBusy: Boolean,
    onBack: () -> Unit,
    onDeviceNameChange: (String) -> Unit,
    onConfirmPair: (code: String, deviceName: String, label: String?) -> Unit,
    onClearPendingDeepLink: () -> Unit,
) {
    val colors = PledTheme.colors
    var codeText by remember(prefillCode) { mutableStateOf(prefillCode.orEmpty()) }
    var labelText by remember { mutableStateOf("") }
    var localDeviceName by remember(deviceName) { mutableStateOf(deviceName) }
    var confirmPairing by remember { mutableStateOf<DeepLinkParser.ParsedPairing?>(pendingDeepLink) }
    var localValidationError by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(pendingDeepLink) {
        if (pendingDeepLink != null) {
            codeText = pendingDeepLink.canonicalCode
            confirmPairing = pendingDeepLink
        }
    }

    val qrLauncher = rememberLauncherForActivityResult(ScanContract()) { result ->
        val scanned = result.contents?.trim().orEmpty()
        if (scanned.isEmpty()) return@rememberLauncherForActivityResult
        when (val parsed = DeepLinkParser.parse(scanned)) {
            is DeepLinkParser.ParseResult.Valid -> {
                codeText = parsed.pairing.canonicalCode
                localValidationError = null
                confirmPairing = parsed.pairing
            }
            is DeepLinkParser.ParseResult.Invalid -> {
                localValidationError = parsed.reason
            }
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(colors.bg)
            .navigationBarsPadding(),
    ) {
        PledTopBar(
            title = "Pair host",
            project = "pled",
            leadingIcon = PledIcons.BackArrow,
            leadingContentDescription = "Back",
            onLeadingClick = onBack,
            actions = {
                Icon(
                    imageVector = PledIcons.Shield,
                    contentDescription = "Screen capture protected",
                    tint = colors.green,
                    modifier = Modifier
                        .padding(end = 8.dp)
                        .size(16.dp),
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

        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Surface(
                color = colors.greenSoft,
                shape = RoundedCornerShape(PledRadii.Md),
                border = BorderStroke(1.dp, colors.green.copy(alpha = 0.28f)),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(
                    text = "Screen capture is disabled on this screen to protect one-time pairing secrets.",
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 9.dp),
                    fontSize = 12.sp,
                    color = colors.green,
                )
            }

            if (localValidationError != null) {
                ErrorBanner(
                    message = localValidationError!!,
                    onDismiss = { localValidationError = null },
                )
            }

            PledSecondaryButton(
                text = "Scan pairing QR",
                leadingIcon = PledIcons.QrScan,
                onClick = {
                    val options = ScanOptions().apply {
                        setCaptureActivity(QrScanActivity::class.java)
                        setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                        setPrompt("Scan Pled Harness pairing QR")
                        setBeepEnabled(false)
                        setOrientationLocked(true)
                    }
                    qrLauncher.launch(options)
                },
                modifier = Modifier.fillMaxWidth(),
            )

            Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
                Text("Pairing code (pled://pair/1/...)", fontSize = 11.5.sp, color = colors.fgDim)
                PledTextField(
                    value = codeText,
                    onValueChange = {
                        codeText = it
                        localValidationError = null
                    },
                    placeholder = "pled://pair/1/...",
                    singleLine = false,
                    minHeight = 84.dp,
                    maxLines = 5,
                    monospace = true,
                )
            }

            Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
                Text("Device name", fontSize = 11.5.sp, color = colors.fgDim)
                PledTextField(
                    value = localDeviceName,
                    onValueChange = {
                        localDeviceName = it
                        onDeviceNameChange(it)
                    },
                    placeholder = "Android",
                )
            }

            Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
                Text("Host label (optional)", fontSize = 11.5.sp, color = colors.fgDim)
                PledTextField(
                    value = labelText,
                    onValueChange = { labelText = it },
                    placeholder = "e.g. workstation or local-dev",
                )
            }

            Spacer(Modifier.height(4.dp))
            PledPrimaryButton(
                text = "Review & pair",
                enabled = !isBusy && codeText.isNotBlank(),
                onClick = {
                    when (val parsed = DeepLinkParser.parse(codeText)) {
                        is DeepLinkParser.ParseResult.Valid -> {
                            localValidationError = null
                            confirmPairing = parsed.pairing
                        }
                        is DeepLinkParser.ParseResult.Invalid -> {
                            localValidationError = parsed.reason
                        }
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }

    confirmPairing?.let { pairing ->
        val nowSeconds = remember(pairing) { Instant.now().epochSecond }
        val expired = pairing.isExpired(nowSeconds)
        val expiryFormatted = remember(pairing.expiresAtEpochSeconds) {
            runCatching {
                DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm")
                    .withZone(ZoneId.systemDefault())
                    .format(Instant.ofEpochSecond(pairing.expiresAtEpochSeconds))
            }.getOrDefault(pairing.expiresAtEpochSeconds.toString())
        }
        val endpointBadge = when (pairing.endpointKind) {
            DeepLinkParser.EndpointKind.SECURE_RELAY -> "Relay WSS" to false
            DeepLinkParser.EndpointKind.LOOPBACK_WS -> "Loopback WS" to true
            DeepLinkParser.EndpointKind.LOOPBACK_TCP -> "Loopback TCP" to true
        }

        ModalBottomSheet(
            onDismissRequest = {
                confirmPairing = null
                onClearPendingDeepLink()
            },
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
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        text = "Confirm host pairing",
                        style = MaterialTheme.typography.titleLarge,
                        color = colors.fgStrong,
                    )
                    EndpointKindBadge(label = endpointBadge.first, isLoopback = endpointBadge.second)
                }

                Surface(
                    color = colors.bgSide,
                    shape = RoundedCornerShape(PledRadii.Md),
                    border = BorderStroke(1.dp, colors.line),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(
                        modifier = Modifier.padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        Text("Endpoint", style = MaterialTheme.typography.labelSmall, color = colors.fgFaint)
                        Text(
                            text = pairing.endpoint,
                            fontSize = 12.sp,
                            fontFamily = FontFamily.Monospace,
                            color = colors.fgStrong,
                        )
                        Spacer(Modifier.height(4.dp))
                        Text("Host key fingerprint", style = MaterialTheme.typography.labelSmall, color = colors.fgFaint)
                        Text(
                            text = pairing.hostKeyFingerprint,
                            fontSize = 11.5.sp,
                            fontFamily = FontFamily.Monospace,
                            color = colors.fgDim,
                        )
                        Spacer(Modifier.height(4.dp))
                        Text(
                            text = if (expired) "Expired at $expiryFormatted" else "Expires $expiryFormatted",
                            fontSize = 11.5.sp,
                            fontFamily = FontFamily.Monospace,
                            color = if (expired) colors.red else colors.fgFaint,
                        )
                    }
                }

                Text(
                    text = "Only confirm if you initiated pairing on this host.",
                    fontSize = 12.sp,
                    color = colors.fgDim,
                )

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.End,
                ) {
                    TextButton(
                        onClick = {
                            confirmPairing = null
                            onClearPendingDeepLink()
                        },
                    ) {
                        Text("Cancel", color = colors.fgDim)
                    }
                    Spacer(Modifier.width(8.dp))
                    PledPrimaryButton(
                        text = "Pair host",
                        height = 34.dp,
                        enabled = !expired && !isBusy,
                        onClick = {
                            val code = pairing.canonicalCode
                            val dev = localDeviceName.trim().ifEmpty { "Android" }
                            val label = labelText.trim().ifEmpty { null }
                            confirmPairing = null
                            onConfirmPair(code, dev, label)
                        },
                    )
                }
            }
        }
    }
}
