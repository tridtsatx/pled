package sh.pled.rc.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import sh.pled.rc.data.AppVisualSettings
import sh.pled.rc.data.AuthUiState
import sh.pled.rc.data.UiDensity
import sh.pled.rc.ui.components.PledIcons
import sh.pled.rc.ui.components.PledPrimaryButton
import sh.pled.rc.ui.components.PledSecondaryButton
import sh.pled.rc.ui.components.PledTextField
import sh.pled.rc.ui.components.PledTopBar
import sh.pled.rc.ui.components.ProviderBrandIcon
import sh.pled.rc.ui.theme.PledRadii
import sh.pled.rc.ui.theme.PledTheme
import kotlin.math.roundToInt

/**
 * RC app visual and device settings mirroring `crates/pled-harness-gui/src/views/settings_row.rs`
 * and `settings_theme.rs`: flat hairline rows, modified dot, inline reset, and live preview.
 */
@Composable
fun AppSettingsScreen(
    settings: AppVisualSettings,
    autoConnectLastHost: Boolean = true,
    deviceName: String,
    authProviders: List<AuthUiState> = emptyList(),
    onBack: () -> Unit,
    onSetDarkTheme: (Boolean) -> Unit,
    onStepUiScale: (Int) -> Unit,
    onResetUiScale: () -> Unit,
    onStepFontScale: (Int) -> Unit,
    onResetFontScale: () -> Unit,
    onStepCodeFontScale: (Int) -> Unit,
    onResetCodeFontScale: () -> Unit,
    onSetDensity: (UiDensity) -> Unit,
    onSetShowThinkingExpanded: (Boolean) -> Unit,
    onSetWrapCodeLines: (Boolean) -> Unit,
    onSetAutoConnectLastHost: (Boolean) -> Unit = {},
    onDeviceNameChange: (String) -> Unit,
    onSaveApiKey: (provider: String, key: String, newAccount: Boolean) -> Unit = { _, _, _ -> },
    onResetAll: () -> Unit,
) {
    val colors = PledTheme.colors
    var localDeviceName by remember(deviceName) { mutableStateOf(deviceName) }
    var authExpanded by remember { mutableStateOf(false) }
    var apiKeyProvider by remember { mutableStateOf("") }
    var apiKeyValue by remember { mutableStateOf("") }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(colors.bg)
            .navigationBarsPadding(),
    ) {
        PledTopBar(
            title = "Settings",
            project = "pled",
            leadingIcon = PledIcons.BackArrow,
            leadingContentDescription = "Back",
            onLeadingClick = onBack,
            actions = {
                if (!settings.isDefault) {
                    Text(
                        text = "Reset",
                        fontSize = 12.sp,
                        color = colors.fgDim,
                        modifier = Modifier
                            .clip(RoundedCornerShape(PledRadii.Sm))
                            .clickable(onClick = onResetAll)
                            .padding(horizontal = 8.dp, vertical = 5.dp),
                    )
                }
            },
        )

        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 14.dp),
        ) {
            LivePreviewCard(settings = settings)

            Spacer(Modifier.height(18.dp))
            SettingsSectionHeading("Appearance")

            SettingsRowShell(
                title = "Theme",
                description = "Switch between dark and light palette.",
                modified = !settings.isDarkTheme,
                onReset = { onSetDarkTheme(true) },
            ) {
                SegmentedStrip(
                    options = listOf("Dark", "Light"),
                    selectedIndex = if (settings.isDarkTheme) 0 else 1,
                    onSelect = { idx -> onSetDarkTheme(idx == 0) },
                )
            }

            SettingsRowShell(
                title = "Interface scale",
                description = "Scale chrome, spacing, controls, and icons (80–130%).",
                modified = settings.uiScale != AppVisualSettings.DEFAULT_SCALE,
                onReset = onResetUiScale,
            ) {
                StepperControl(
                    valueLabel = "${settings.uiScalePercent}%",
                    canDecrement = settings.uiScale > AppVisualSettings.UI_SCALE_MIN + 0.001f,
                    canIncrement = settings.uiScale < AppVisualSettings.UI_SCALE_MAX - 0.001f,
                    decrementDescription = "Decrease interface scale",
                    incrementDescription = "Increase interface scale",
                    onDecrement = { onStepUiScale(-1) },
                    onIncrement = { onStepUiScale(1) },
                )
            }

            SettingsRowShell(
                title = "Font size",
                description = "Scale UI and prose text size (80–140%).",
                modified = settings.fontScale != AppVisualSettings.DEFAULT_SCALE,
                onReset = onResetFontScale,
            ) {
                StepperControl(
                    valueLabel = "${settings.bodyFontSp} sp",
                    canDecrement = settings.fontScale > AppVisualSettings.FONT_SCALE_MIN + 0.001f,
                    canIncrement = settings.fontScale < AppVisualSettings.FONT_SCALE_MAX - 0.001f,
                    decrementDescription = "Decrease font size",
                    incrementDescription = "Increase font size",
                    onDecrement = { onStepFontScale(-1) },
                    onIncrement = { onStepFontScale(1) },
                )
            }

            SettingsRowShell(
                title = "Code font size",
                description = "Adjust monospace code, diff, and tool output size.",
                modified = settings.codeFontScale != AppVisualSettings.DEFAULT_SCALE,
                onReset = onResetCodeFontScale,
            ) {
                StepperControl(
                    valueLabel = "${settings.codeFontSp} sp",
                    canDecrement = settings.codeFontScale > AppVisualSettings.CODE_FONT_SCALE_MIN + 0.001f,
                    canIncrement = settings.codeFontScale < AppVisualSettings.CODE_FONT_SCALE_MAX - 0.001f,
                    decrementDescription = "Decrease code font size",
                    incrementDescription = "Increase code font size",
                    onDecrement = { onStepCodeFontScale(-1) },
                    onIncrement = { onStepCodeFontScale(1) },
                )
            }

            SettingsRowShell(
                title = "Density",
                description = "Spacing between messages and blocks in the transcript.",
                modified = settings.density != UiDensity.DEFAULT,
                onReset = { onSetDensity(UiDensity.DEFAULT) },
                stacked = true,
            ) {
                SegmentedStrip(
                    options = UiDensity.entries.map { it.label },
                    selectedIndex = UiDensity.entries.indexOf(settings.density),
                    onSelect = { idx -> onSetDensity(UiDensity.entries[idx]) },
                    fillWidth = true,
                )
            }

            Spacer(Modifier.height(18.dp))
            SettingsSectionHeading("Transcript")

            SettingsRowShell(
                title = "Show thinking expanded",
                description = "Open reasoning blocks by default in the chat transcript.",
                modified = settings.showThinkingExpanded,
                onReset = { onSetShowThinkingExpanded(false) },
            ) {
                PledSwitch(
                    checked = settings.showThinkingExpanded,
                    onCheckedChange = onSetShowThinkingExpanded,
                )
            }

            SettingsRowShell(
                title = "Wrap long code lines",
                description = "Wrap code and tool output instead of horizontal scrolling.",
                modified = settings.wrapCodeLines,
                onReset = { onSetWrapCodeLines(false) },
            ) {
                PledSwitch(
                    checked = settings.wrapCodeLines,
                    onCheckedChange = onSetWrapCodeLines,
                )
            }

            Spacer(Modifier.height(18.dp))
            SettingsSectionHeading("Connection")

            SettingsRowShell(
                title = "Auto-connect to last host",
                description = "Automatically connect to the most recently used host on launch.",
                modified = !autoConnectLastHost,
                onReset = { onSetAutoConnectLastHost(true) },
            ) {
                PledSwitch(
                    checked = autoConnectLastHost,
                    onCheckedChange = onSetAutoConnectLastHost,
                )
            }

            Spacer(Modifier.height(18.dp))
            SettingsSectionHeading("Device")

            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text("Device name", fontSize = 13.sp, color = colors.fgStrong)
                Text(
                    "Shown on the host when approving or listing paired devices.",
                    fontSize = 11.5.sp,
                    color = colors.fgDim,
                )
                PledTextField(
                    value = localDeviceName,
                    onValueChange = {
                        localDeviceName = it
                        onDeviceNameChange(it)
                    },
                    placeholder = "Android",
                )
            }

            if (authProviders.isNotEmpty()) {
                Spacer(Modifier.height(14.dp))
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(PledRadii.Sm))
                        .clickable { authExpanded = !authExpanded }
                        .padding(vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Icon(
                        imageVector = if (authExpanded) PledIcons.ChevronDown else PledIcons.ChevronRight,
                        contentDescription = null,
                        tint = colors.fgFaint,
                        modifier = Modifier.size(13.dp),
                    )
                    Text(
                        text = "Provider auth (${authProviders.size})",
                        fontSize = 11.5.sp,
                        fontWeight = FontWeight.Medium,
                        fontFamily = FontFamily.Monospace,
                        color = colors.fgFaint,
                    )
                }
                HorizontalDivider(thickness = 1.dp, color = colors.line)
                if (authExpanded) {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(vertical = 10.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        authProviders.forEach { auth ->
                            val stateColor = when (auth.state) {
                                "configured" -> colors.green
                                "needs_attention" -> colors.yellow
                                else -> colors.fgFaint
                            }
                            Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(PledRadii.Md))
                                    .background(colors.surface)
                                    .border(1.dp, colors.line, RoundedCornerShape(PledRadii.Md))
                                    .padding(10.dp),
                                verticalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    ProviderBrandIcon(provider = auth.id, size = 14.dp, tint = colors.fgDim)
                                    Text(
                                        text = auth.displayName,
                                        fontSize = 13.sp,
                                        color = colors.fgStrong,
                                        modifier = Modifier.weight(1f),
                                    )
                                    Text(
                                        text = auth.state.replace('_', ' '),
                                        fontSize = 10.5.sp,
                                        fontFamily = FontFamily.Monospace,
                                        color = stateColor,
                                    )
                                }
                                Text(auth.detail, fontSize = 11.5.sp, color = colors.fgDim)
                                auth.reason?.takeIf { it.isNotBlank() }?.let {
                                    Text(it, fontSize = 11.5.sp, color = colors.yellow)
                                }
                                PledSecondaryButton(
                                    text = "Set API key",
                                    compact = true,
                                    height = 28.dp,
                                    onClick = { apiKeyProvider = auth.id },
                                )
                            }
                        }
                        if (apiKeyProvider.isNotBlank()) {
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
                                PledSecondaryButton(
                                    text = "Cancel",
                                    compact = true,
                                    height = 30.dp,
                                    onClick = {
                                        apiKeyProvider = ""
                                        apiKeyValue = ""
                                    },
                                )
                                Spacer(Modifier.width(8.dp))
                                PledPrimaryButton(
                                    text = "Save key",
                                    compact = true,
                                    height = 30.dp,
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

            if (!settings.isDefault) {
                Spacer(Modifier.height(14.dp))
                PledSecondaryButton(
                    text = "Reset appearance to defaults",
                    onClick = onResetAll,
                    modifier = Modifier.fillMaxWidth(),
                )
            }

            Spacer(Modifier.height(20.dp))
        }
    }
}

@Composable
private fun LivePreviewCard(settings: AppVisualSettings) {
    val colors = PledTheme.colors
    val gap = (7f * settings.density.spacingFactor).dp
    val codeSp = (12f * settings.codeFontScale).sp
    val shape = RoundedCornerShape(PledRadii.Md)

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(colors.bgSide)
            .border(1.dp, colors.line, shape)
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(gap),
    ) {
        Text(
            text = "PREVIEW",
            fontSize = 10.sp,
            fontFamily = FontFamily.Monospace,
            color = colors.fgFaint,
        )

        // Borderless user block preview
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(PledRadii.Md))
                .background(colors.surface)
                .padding(horizontal = 10.dp, vertical = (7f * settings.density.spacingFactor).dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = "Scale the interface and adjust code font size.",
                fontSize = 13.5.sp,
                lineHeight = 19.sp,
                color = colors.fgStrong,
            )
            Text("Turn 1", fontSize = 10.5.sp, color = colors.fgFaint)
        }

        // Bare assistant text + single-line tool row
        Text(
            text = "Updated layout metrics and verified tests.",
            fontSize = 13.5.sp,
            lineHeight = 19.sp,
            color = colors.fg,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            Icon(PledIcons.ChevronRight, contentDescription = null, tint = colors.fgFaint, modifier = Modifier.size(11.dp))
            Icon(PledIcons.Terminal, contentDescription = null, tint = colors.fgDim, modifier = Modifier.size(12.dp))
            Text("Bash", fontSize = 12.sp, color = colors.fg)
            Text("$", fontSize = 11.5.sp, fontFamily = FontFamily.Monospace, color = colors.fgFaint)
            Text(
                text = "gradle testDebugUnitTest",
                fontSize = 11.5.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgDim,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text("1.2s", fontSize = 10.5.sp, fontFamily = FontFamily.Monospace, color = colors.fgFaint)
            Icon(PledIcons.Check, contentDescription = null, tint = colors.green, modifier = Modifier.size(12.dp))
        }

        // Mini code block respecting wrapCodeLines + codeFontScale
        val codeSample = "val scale = ${(settings.uiScale * 100).roundToInt()}%; val wrap = ${settings.wrapCodeLines} // live preview"
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(PledRadii.Sm))
                .background(colors.bg)
                .border(1.dp, colors.line, RoundedCornerShape(PledRadii.Sm))
                .padding(horizontal = 8.dp, vertical = 6.dp),
        ) {
            Text(
                text = codeSample,
                fontSize = codeSp,
                lineHeight = (codeSp.value + 5).sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fg,
                softWrap = settings.wrapCodeLines,
                modifier = if (settings.wrapCodeLines) {
                    Modifier.fillMaxWidth()
                } else {
                    Modifier.horizontalScroll(rememberScrollState())
                },
            )
        }
    }
}

@Composable
private fun SettingsSectionHeading(text: String) {
    val colors = PledTheme.colors
    Text(
        text = text,
        fontSize = 11.5.sp,
        fontWeight = FontWeight.Medium,
        fontFamily = FontFamily.Monospace,
        color = colors.fgFaint,
        modifier = Modifier.padding(bottom = 4.dp),
    )
    HorizontalDivider(thickness = 1.dp, color = colors.line)
}

@Composable
private fun SettingsRowShell(
    title: String,
    description: String,
    modified: Boolean,
    onReset: () -> Unit,
    stacked: Boolean = false,
    control: @Composable () -> Unit,
) {
    val colors = PledTheme.colors
    Column(modifier = Modifier.fillMaxWidth()) {
        if (stacked) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(vertical = 11.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    SettingsRowLabel(
                        title = title,
                        description = description,
                        modified = modified,
                        modifier = Modifier.weight(1f),
                    )
                    if (modified) {
                        InlineResetAction(onReset = onReset)
                    }
                }
                control()
            }
        } else {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(vertical = 11.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                SettingsRowLabel(
                    title = title,
                    description = description,
                    modified = modified,
                    modifier = Modifier.weight(1f),
                )
                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    control()
                    if (modified) {
                        InlineResetAction(onReset = onReset)
                    }
                }
            }
        }
        HorizontalDivider(thickness = 1.dp, color = colors.line)
    }
}

@Composable
private fun SettingsRowLabel(
    title: String,
    description: String,
    modified: Boolean,
    modifier: Modifier = Modifier,
) {
    val colors = PledTheme.colors
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(text = title, fontSize = 13.sp, color = colors.fgStrong)
            if (modified) {
                Box(
                    modifier = Modifier
                        .size(6.dp)
                        .clip(CircleShape)
                        .background(colors.yellow),
                )
            }
        }
        Text(text = description, fontSize = 11.5.sp, lineHeight = 15.5.sp, color = colors.fgDim)
    }
}

@Composable
private fun InlineResetAction(onReset: () -> Unit) {
    val colors = PledTheme.colors
    Text(
        text = "Reset",
        fontSize = 11.sp,
        fontFamily = FontFamily.Monospace,
        color = colors.fgFaint,
        modifier = Modifier
            .clip(RoundedCornerShape(PledRadii.Xs))
            .clickable(onClick = onReset)
            .padding(horizontal = 4.dp, vertical = 1.dp),
    )
}

@Composable
private fun StepperControl(
    valueLabel: String,
    canDecrement: Boolean,
    canIncrement: Boolean,
    decrementDescription: String,
    incrementDescription: String,
    onDecrement: () -> Unit,
    onIncrement: () -> Unit,
) {
    val colors = PledTheme.colors
    val shape = RoundedCornerShape(PledRadii.Sm)
    Row(
        modifier = Modifier
            .clip(shape)
            .background(colors.surface2)
            .border(1.dp, colors.lineStrong, shape),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .size(width = 28.dp, height = 28.dp)
                .clickable(enabled = canDecrement, onClick = onDecrement),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = "−",
                fontSize = 15.sp,
                fontFamily = FontFamily.Monospace,
                color = if (canDecrement) colors.fgStrong else colors.fgFaint,
                modifier = Modifier,
            )
        }
        Box(
            modifier = Modifier
                .width(1.dp)
                .height(18.dp)
                .background(colors.line),
        )
        Box(
            modifier = Modifier
                .width(54.dp)
                .height(28.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = valueLabel,
                fontSize = 11.5.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgStrong,
                maxLines = 1,
            )
        }
        Box(
            modifier = Modifier
                .width(1.dp)
                .height(18.dp)
                .background(colors.line),
        )
        Box(
            modifier = Modifier
                .size(width = 28.dp, height = 28.dp)
                .clickable(enabled = canIncrement, onClick = onIncrement),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = "+",
                fontSize = 15.sp,
                fontFamily = FontFamily.Monospace,
                color = if (canIncrement) colors.fgStrong else colors.fgFaint,
            )
        }
    }
    // Keep descriptions referenced cleanly for readability/tooling
    if (decrementDescription.isEmpty() && incrementDescription.isEmpty()) Spacer(Modifier.width(0.dp))
}

@Composable
private fun SegmentedStrip(
    options: List<String>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    fillWidth: Boolean = false,
) {
    val colors = PledTheme.colors
    val outer = RoundedCornerShape(PledRadii.Sm)
    Row(
        modifier = (if (fillWidth) Modifier.fillMaxWidth() else Modifier)
            .clip(outer)
            .background(colors.bgSide)
            .border(1.dp, colors.line, outer)
            .padding(2.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        options.forEachIndexed { index, label ->
            val selected = index == selectedIndex
            val segShape = RoundedCornerShape(PledRadii.Xs)
            Box(
                modifier = (if (fillWidth) Modifier.weight(1f) else Modifier)
                    .height(24.dp)
                    .clip(segShape)
                    .background(if (selected) colors.sel else Color.Transparent)
                    .clickable { onSelect(index) }
                    .padding(horizontal = 10.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = label,
                    fontSize = 11.5.sp,
                    fontWeight = if (selected) FontWeight.Medium else FontWeight.Normal,
                    color = if (selected) colors.fgStrong else colors.fgDim,
                    maxLines = 1,
                )
            }
        }
    }
}

/**
 * Crisp rectangular switch matching desktop `components.switch` (`30×17dp` track, `11dp` square knob).
 */
@Composable
private fun PledSwitch(
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    val colors = PledTheme.colors
    val trackShape = RoundedCornerShape(PledRadii.Md)
    val knobShape = RoundedCornerShape(PledRadii.Xs)
    Box(
        modifier = Modifier
            .size(width = 34.dp, height = 20.dp)
            .clip(trackShape)
            .background(if (checked) colors.accent else colors.surface2)
            .border(1.dp, if (checked) colors.accent else colors.lineStrong, trackShape)
            .clickable { onCheckedChange(!checked) }
            .padding(3.dp),
        contentAlignment = if (checked) Alignment.CenterEnd else Alignment.CenterStart,
    ) {
        Box(
            modifier = Modifier
                .size(12.dp)
                .clip(knobShape)
                .background(if (checked) colors.onAccent else colors.fgDim),
        )
    }
}
