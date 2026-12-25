package sh.pled.rc.ui.screens

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import sh.pled.rc.data.AuthUiState
import sh.pled.rc.data.ModelUiState
import sh.pled.rc.data.PendingAttachmentUi
import sh.pled.rc.data.SessionUiState
import sh.pled.rc.ui.components.PledBrailleSpinner
import sh.pled.rc.ui.components.PledChip
import sh.pled.rc.ui.components.PledIconButton
import sh.pled.rc.ui.components.PledIcons
import sh.pled.rc.ui.components.PledPrimaryButton
import sh.pled.rc.ui.components.PledSecondaryButton
import sh.pled.rc.ui.components.PledTextField
import sh.pled.rc.ui.components.ProviderBrandIcon
import sh.pled.rc.ui.theme.PledRadii
import sh.pled.rc.ui.theme.PledTheme

/**
 * Unified Pled Harness prompt composer mirroring `crates/pled-harness-gui/src/composer/{mod.rs,footer.rs}`:
 * single `surface2` (`#1F1F1F`) bordered box (`PledRadii.Md`), optional attachment strip, bare
 * multi-line input, and inside footer bar with compact mode/model/effort controls + crisp Send button.
 */
@Composable
fun ComposerBar(
    text: String,
    session: SessionUiState?,
    models: List<ModelUiState>,
    pendingAttachments: List<PendingAttachmentUi>,
    turnActive: Boolean,
    onTextChange: (String) -> Unit,
    onSend: () -> Unit,
    onInterrupt: () -> Unit,
    onAttachUri: (Uri) -> Unit,
    onRemoveAttachment: (Int) -> Unit,
    onOpenModePicker: () -> Unit,
    onOpenModelPicker: () -> Unit,
    onOpenEffortPicker: () -> Unit,
) {
    val colors = PledTheme.colors
    var showAttachMenu by remember { mutableStateOf(false) }

    val filePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) onAttachUri(uri)
    }
    val photoPicker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) onAttachUri(uri)
    }

    val isShellDraft = text.startsWith("!")
    val canSend = (text.isNotBlank() || pendingAttachments.any { it.uploadedHash != null }) &&
        pendingAttachments.none { it.isUploading }
    val cardShape = RoundedCornerShape(PledRadii.Md)
    val currentMode = session?.mode?.ifBlank { "build" } ?: "build"
    val isBypass = !isShellDraft && currentMode.equals("bypass", ignoreCase = true)
    val matchedModel = models.firstOrNull {
        it.provider == session?.provider && it.model == session?.model
    }
    val modelShort = matchedModel?.displayName?.takeIf { it.isNotBlank() }
        ?: session?.model?.substringAfterLast('/')?.takeIf { it.isNotBlank() }
        ?: "model"
    val effortLabel = session?.effort?.takeIf { it.isNotBlank() } ?: ""

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 10.dp),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(cardShape)
                .background(colors.surface2)
                .border(1.dp, if (isShellDraft) colors.lineStrong else colors.line, cardShape),
        ) {
            if (pendingAttachments.isNotEmpty()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState())
                        .padding(start = 10.dp, end = 10.dp, top = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    pendingAttachments.forEachIndexed { index, attachment ->
                        Row(
                            modifier = Modifier
                                .clip(RoundedCornerShape(PledRadii.Sm))
                                .background(colors.surface)
                                .border(1.dp, colors.line, RoundedCornerShape(PledRadii.Sm))
                                .padding(start = 7.dp, end = 3.dp, top = 3.dp, bottom = 3.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(5.dp),
                        ) {
                            if (attachment.isUploading) {
                                PledBrailleSpinner(color = colors.accent, size = 11.dp, live = true)
                            }
                            Text(
                                text = attachment.name,
                                fontSize = 11.sp,
                                color = colors.fg,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            PledIconButton(
                                icon = PledIcons.CloseX,
                                contentDescription = "Remove attachment",
                                onClick = { onRemoveAttachment(index) },
                                size = 18.dp,
                                iconSize = 11.dp,
                                tint = colors.fgFaint,
                            )
                        }
                    }
                }
            }

            // Bare input area
            val inputStyle = TextStyle(
                color = colors.fgStrong,
                fontSize = 14.sp,
                lineHeight = 20.sp,
                fontFamily = if (isShellDraft) FontFamily.Monospace else FontFamily.Default,
            )
            BasicTextField(
                value = text,
                onValueChange = onTextChange,
                textStyle = inputStyle,
                cursorBrush = SolidColor(colors.accent),
                maxLines = 5,
                decorationBox = { inner ->
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 38.dp)
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                    ) {
                        if (text.isEmpty()) {
                            Text(
                                text = if (turnActive) "Steer or queue a message…" else "Message Pled…",
                                style = inputStyle.copy(color = colors.fgFaint),
                            )
                        }
                        inner()
                    }
                },
            )

            // Footer toolbar inside composer box (matching composer/footer.rs)
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 6.dp, end = 6.dp, bottom = 6.dp, top = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Box {
                    PledIconButton(
                        icon = PledIcons.Attach,
                        contentDescription = "Attach file or photo",
                        onClick = { showAttachMenu = true },
                        size = 26.dp,
                        iconSize = 15.dp,
                        tint = colors.fgDim,
                    )
                    DropdownMenu(
                        expanded = showAttachMenu,
                        onDismissRequest = { showAttachMenu = false },
                        containerColor = colors.raised,
                        shape = RoundedCornerShape(PledRadii.Md),
                    ) {
                        DropdownMenuItem(
                            text = { Text("Photo / image", color = colors.fg, fontSize = 13.sp) },
                            onClick = {
                                showAttachMenu = false
                                photoPicker.launch(
                                    PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly),
                                )
                            },
                        )
                        DropdownMenuItem(
                            text = { Text("File", color = colors.fg, fontSize = 13.sp) },
                            onClick = {
                                showAttachMenu = false
                                filePicker.launch(arrayOf("*/*"))
                            },
                        )
                    }
                }

                // Square icon-only mode button matching desktop composer/footer.rs
                val modeTint = when {
                    isShellDraft -> colors.fg
                    isBypass -> colors.red
                    else -> colors.fgDim
                }
                val modeBorder = if (isBypass) colors.red.copy(alpha = 0.45f) else colors.lineStrong
                val modeBg = if (isBypass) colors.redSoft else Color.Transparent
                Box(
                    modifier = Modifier
                        .size(28.dp)
                        .clip(RoundedCornerShape(PledRadii.Sm))
                        .background(modeBg)
                        .border(1.dp, modeBorder, RoundedCornerShape(PledRadii.Sm))
                        .clickable(enabled = !isShellDraft, onClick = onOpenModePicker),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = if (isShellDraft) PledIcons.Terminal else modeIconVector(currentMode),
                        contentDescription = if (isShellDraft) "Shell mode" else "Permission mode: $currentMode",
                        tint = modeTint,
                        modifier = Modifier.size(14.dp),
                    )
                }

                Spacer(modifier = Modifier.weight(1f))

                // Model chip with provider brand icon (matching desktop composer/model_chip.rs)
                Row(
                    modifier = Modifier
                        .weight(1f, fill = false)
                        .clip(RoundedCornerShape(PledRadii.Sm))
                        .clickable(onClick = onOpenModelPicker)
                        .padding(horizontal = 6.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                ) {
                    ProviderBrandIcon(
                        provider = session?.provider,
                        size = 14.dp,
                        tint = colors.fgDim,
                    )
                    Text(
                        text = modelShort,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                        color = colors.fg,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }

                // Separate reasoning effort button
                if (effortLabel.isNotEmpty() && !isShellDraft) {
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(PledRadii.Sm))
                            .clickable(onClick = onOpenEffortPicker)
                            .padding(horizontal = 5.dp, vertical = 4.dp),
                    ) {
                        Text(
                            text = effortLabel,
                            fontSize = 12.sp,
                            color = colors.fgDim,
                            maxLines = 1,
                        )
                    }
                }

                if (turnActive) {
                    Box(
                        modifier = Modifier
                            .size(28.dp)
                            .clip(RoundedCornerShape(PledRadii.Sm))
                            .background(colors.redSoft)
                            .border(1.dp, colors.red.copy(alpha = 0.45f), RoundedCornerShape(PledRadii.Sm))
                            .clickable(onClick = onInterrupt),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            imageVector = PledIcons.Stop,
                            contentDescription = "Stop",
                            tint = colors.red,
                            modifier = Modifier.size(13.dp),
                        )
                    }
                } else {
                    Box(
                        modifier = Modifier
                            .size(28.dp)
                            .clip(RoundedCornerShape(PledRadii.Sm))
                            .background(if (canSend) colors.accent else colors.hover)
                            .clickable(enabled = canSend, onClick = onSend),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            imageVector = PledIcons.EnterArrow,
                            contentDescription = "Send",
                            tint = if (canSend) colors.onAccent else colors.fgFaint,
                            modifier = Modifier.size(16.dp),
                        )
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SessionSettingsSheet(
    session: SessionUiState?,
    models: List<ModelUiState>,
    authProviders: List<AuthUiState>,
    isDarkTheme: Boolean,
    onToggleTheme: () -> Unit,
    onOpenAppSettings: () -> Unit,
    onDismiss: () -> Unit,
    onRefreshModels: () -> Unit,
    onSelectModel: (provider: String, model: String) -> Unit,
    onSelectEffort: (String) -> Unit,
    onSelectMode: (String) -> Unit,
    onSaveApiKey: (provider: String, key: String, newAccount: Boolean) -> Unit,
) {
    val colors = PledTheme.colors
    val modes = listOf("build", "auto", "plan", "bypass")
    val defaultEfforts = listOf("low", "medium", "high", "xhigh", "max")
    val activeModel = models.firstOrNull {
        it.provider == session?.provider && it.model == session?.model
    }
    val effortChoices = activeModel?.supportedEfforts?.takeIf { it.isNotEmpty() } ?: defaultEfforts

    var apiKeyProvider by remember { mutableStateOf("") }
    var apiKeyValue by remember { mutableStateOf("") }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        containerColor = colors.raised,
        shape = RoundedCornerShape(topStart = PledRadii.Lg, topEnd = PledRadii.Lg),
        dragHandle = null,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 18.dp)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("Session settings", style = MaterialTheme.typography.titleLarge, color = colors.fgStrong)
                Row(horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                    PledIconButton(
                        icon = if (isDarkTheme) PledIcons.Sun else PledIcons.Moon,
                        contentDescription = if (isDarkTheme) "Switch to light theme" else "Switch to dark theme",
                        onClick = onToggleTheme,
                    )
                    PledIconButton(
                        icon = PledIcons.Refresh,
                        contentDescription = "Refresh models",
                        onClick = onRefreshModels,
                    )
                }
            }

            // Theme row
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(PledRadii.Md))
                    .background(colors.surface)
                    .border(1.dp, colors.line, RoundedCornerShape(PledRadii.Md))
                    .clickable(onClick = onToggleTheme)
                    .padding(horizontal = 12.dp, vertical = 9.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text("Theme", fontSize = 13.sp, color = colors.fg)
                PledChip(
                    text = if (isDarkTheme) "Dark" else "Light",
                    fg = colors.fgStrong,
                    bg = colors.surface2,
                    border = colors.lineStrong,
                    monospace = true,
                )
            }

            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(PledRadii.Md))
                    .background(colors.surface)
                    .border(1.dp, colors.line, RoundedCornerShape(PledRadii.Md))
                    .clickable(onClick = onOpenAppSettings)
                    .padding(horizontal = 12.dp, vertical = 9.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text("Appearance & scale", fontSize = 13.sp, color = colors.fg)
                Icon(
                    imageVector = PledIcons.ChevronRight,
                    contentDescription = "Open appearance settings",
                    tint = colors.fgDim,
                    modifier = Modifier.size(15.dp),
                )
            }

            Text("Mode", fontSize = 11.5.sp, color = colors.fgDim)
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                modes.forEach { mode ->
                    val selected = session?.mode == mode
                    PledChip(
                        text = mode,
                        fg = if (selected) colors.onAccent else colors.fgDim,
                        bg = if (selected) colors.accent else colors.surface2,
                        border = if (selected) colors.accent else colors.lineStrong,
                        monospace = true,
                        onClick = { onSelectMode(mode) },
                    )
                }
            }

            Text("Reasoning effort", fontSize = 11.5.sp, color = colors.fgDim)
            Row(
                modifier = Modifier.horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                effortChoices.forEach { effort ->
                    val selected = session?.effort == effort
                    PledChip(
                        text = effort,
                        fg = if (selected) colors.onAccent else colors.fgDim,
                        bg = if (selected) colors.accent else colors.surface2,
                        border = if (selected) colors.accent else colors.lineStrong,
                        monospace = true,
                        onClick = { onSelectEffort(effort) },
                    )
                }
            }

            HorizontalDivider(thickness = 1.dp, color = colors.line)
            Text("Model", fontSize = 11.5.sp, color = colors.fgDim)
            if (models.isEmpty()) {
                Text(
                    "No models reported yet. Tap refresh to query the host.",
                    fontSize = 12.sp,
                    color = colors.fgFaint,
                )
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    models.forEach { model ->
                        val selected = session?.provider == model.provider && session?.model == model.model
                        Surface(
                            color = if (selected) colors.sel else colors.surface,
                            shape = RoundedCornerShape(PledRadii.Md),
                            border = BorderStroke(1.dp, if (selected) colors.lineStrong else colors.line),
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable { onSelectModel(model.provider, model.model) },
                        ) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 12.dp, vertical = 9.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.SpaceBetween,
                            ) {
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(
                                        text = model.displayName,
                                        fontSize = 13.sp,
                                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                                        color = if (selected) colors.fgStrong else colors.fg,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Text(
                                        text = "${model.provider}/${model.model}",
                                        fontSize = 11.sp,
                                        fontFamily = FontFamily.Monospace,
                                        color = colors.fgFaint,
                                    )
                                }
                                if (selected) {
                                    Icon(
                                        imageVector = PledIcons.Check,
                                        contentDescription = "Active",
                                        tint = colors.fgStrong,
                                        modifier = Modifier.size(16.dp),
                                    )
                                }
                            }
                        }
                    }
                }
            }

            HorizontalDivider(thickness = 1.dp, color = colors.line)
            Text("Provider auth", fontSize = 11.5.sp, color = colors.fgDim)
            authProviders.forEach { auth ->
                val stateColor = when (auth.state) {
                    "configured" -> colors.green
                    "needs_attention" -> colors.yellow
                    else -> colors.fgFaint
                }
                Surface(
                    color = colors.surface,
                    shape = RoundedCornerShape(PledRadii.Md),
                    border = BorderStroke(1.dp, colors.line),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(
                        modifier = Modifier.padding(11.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(auth.displayName, fontSize = 13.sp, color = colors.fgStrong)
                            Text(
                                text = auth.state.replace('_', ' '),
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                color = stateColor,
                            )
                        }
                        Text(auth.detail, fontSize = 12.sp, color = colors.fgDim)
                        auth.reason?.takeIf { it.isNotBlank() }?.let {
                            Text(it, fontSize = 12.sp, color = colors.yellow)
                        }
                        Spacer(Modifier.height(2.dp))
                        PledSecondaryButton(
                            text = "Set API key",
                            compact = true,
                            height = 28.dp,
                            onClick = { apiKeyProvider = auth.id },
                        )
                    }
                }
            }

            if (apiKeyProvider.isNotBlank()) {
                Spacer(Modifier.height(2.dp))
                Text("API key for $apiKeyProvider", fontSize = 11.5.sp, color = colors.fgDim)
                PledTextField(
                    value = apiKeyValue,
                    onValueChange = { apiKeyValue = it },
                    placeholder = "sk-…",
                    monospace = true,
                    visualTransformation = PasswordVisualTransformation(),
                )
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.End,
                ) {
                    TextButton(onClick = {
                        apiKeyProvider = ""
                        apiKeyValue = ""
                    }) { Text("Cancel", color = colors.fgDim) }
                    Spacer(Modifier.width(8.dp))
                    PledPrimaryButton(
                        text = "Save key",
                        compact = true,
                        height = 32.dp,
                        enabled = apiKeyValue.isNotBlank(),
                        onClick = {
                            onSaveApiKey(apiKeyProvider, apiKeyValue, false)
                            apiKeyProvider = ""
                            apiKeyValue = ""
                        },
                    )
                }
            }
        }
    }
}
