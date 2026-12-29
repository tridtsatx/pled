package sh.pled.rc.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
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
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import sh.pled.rc.data.ModelDisplayFormatter
import sh.pled.rc.data.ModelUiState
import sh.pled.rc.data.SessionUiState
import sh.pled.rc.ui.components.PledIconButton
import sh.pled.rc.ui.components.PledIcons
import sh.pled.rc.ui.components.PledTextField
import sh.pled.rc.ui.components.ProviderBrandIcon
import sh.pled.rc.ui.theme.PledRadii
import sh.pled.rc.ui.theme.PledTheme

internal data class ModeOptionSpec(
    val id: String,
    val title: String,
    val description: String,
    val icon: ImageVector,
    val isDanger: Boolean = false,
)

internal val PLED_MODES: List<ModeOptionSpec> = listOf(
    ModeOptionSpec("build", "Build", "Ask before edits and shell commands", PledIcons.Wrench),
    ModeOptionSpec("auto", "Auto", "Apply edits automatically; ask on risky commands", PledIcons.Bolt),
    ModeOptionSpec("plan", "Plan", "Read-only exploration and planning", PledIcons.Eye),
    ModeOptionSpec("bypass", "Bypass", "Auto-allow tool calls except catastrophic ops", PledIcons.AlertTriangle, isDanger = true),
)

internal fun modeIconVector(mode: String): ImageVector = when (mode.lowercase()) {
    "auto" -> PledIcons.Bolt
    "plan" -> PledIcons.Eye
    "bypass" -> PledIcons.AlertTriangle
    else -> PledIcons.Wrench
}

private fun formatContextWindow(tokens: Int): String? = when {
    tokens <= 0 -> null
    tokens >= 1_000_000 -> if (tokens % 1_000_000 == 0) "${tokens / 1_000_000}M" else "${String.format("%.1f", tokens / 1_000_000f)}M"
    tokens >= 1_000 -> "${tokens / 1_000}k"
    else -> "$tokens"
}

/**
 * Clean, dedicated model picker mirroring Pled Harness desktop: search, provider filter tabs
 * with brand icons, model rows with context/vision/reasoning badges — no theme, mode, or auth clutter.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ModelPickerSheet(
    session: SessionUiState?,
    models: List<ModelUiState>,
    onDismiss: () -> Unit,
    onRefreshModels: () -> Unit,
    onSelectModel: (provider: String, model: String) -> Unit,
) {
    val colors = PledTheme.colors
    var query by remember { mutableStateOf("") }
    var selectedProvider by remember { mutableStateOf<String?>(null) }

    val providers = remember(models) {
        models.map { it.provider }.distinct().sorted()
    }
    val filtered = remember(models, query, selectedProvider) {
        val needle = query.trim().lowercase()
        models.filter { m ->
            val matchesProvider = selectedProvider == null || m.provider == selectedProvider
            val matchesQuery = needle.isEmpty() ||
                m.displayName.lowercase().contains(needle) ||
                m.model.lowercase().contains(needle) ||
                m.provider.lowercase().contains(needle)
            matchesProvider && matchesQuery
        }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        containerColor = colors.raised,
        shape = RoundedCornerShape(topStart = PledRadii.Lg, topEnd = PledRadii.Lg),
        dragHandle = null,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 560.dp)
                .padding(top = 14.dp, bottom = 12.dp)
                .navigationBarsPadding(),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    text = "Model",
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.fgStrong,
                )
                Text(
                    text = "${filtered.size}",
                    fontSize = 11.5.sp,
                    fontFamily = FontFamily.Monospace,
                    color = colors.fgFaint,
                    modifier = Modifier.weight(1f),
                )
                PledIconButton(
                    icon = PledIcons.Refresh,
                    contentDescription = "Refresh models",
                    onClick = onRefreshModels,
                    size = 28.dp,
                    iconSize = 15.dp,
                )
                PledIconButton(
                    icon = PledIcons.CloseX,
                    contentDescription = "Close",
                    onClick = onDismiss,
                    size = 28.dp,
                    iconSize = 14.dp,
                )
            }

            Spacer(Modifier.height(10.dp))
            Box(modifier = Modifier.padding(horizontal = 16.dp)) {
                PledTextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = "Search models or providers…",
                    minHeight = 34.dp,
                    leadingIcon = PledIcons.Search,
                    trailing = if (query.isNotEmpty()) {
                        {
                            PledIconButton(
                                icon = PledIcons.CloseX,
                                contentDescription = "Clear search",
                                onClick = { query = "" },
                                size = 20.dp,
                                iconSize = 12.dp,
                                tint = colors.fgFaint,
                            )
                        }
                    } else {
                        null
                    },
                )
            }

            if (providers.size > 1) {
                Spacer(Modifier.height(8.dp))
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState())
                        .padding(horizontal = 16.dp),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    ProviderFilterChip(
                        label = "All",
                        provider = null,
                        selected = selectedProvider == null,
                        onClick = { selectedProvider = null },
                    )
                    providers.forEach { provider ->
                        ProviderFilterChip(
                            label = provider,
                            provider = provider,
                            selected = selectedProvider == provider,
                            onClick = {
                                selectedProvider = if (selectedProvider == provider) null else provider
                            },
                        )
                    }
                }
            }

            Spacer(Modifier.height(10.dp))
            HorizontalDivider(thickness = 1.dp, color = colors.line)

            if (filtered.isEmpty()) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 28.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = if (models.isEmpty()) "No models reported yet. Tap refresh to query the host." else "No matching models.",
                        fontSize = 12.5.sp,
                        color = colors.fgFaint,
                    )
                }
            } else {
                LazyColumn(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f, fill = false),
                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    items(filtered, key = { "${it.provider}/${it.model}" }) { model ->
                        val selected = session?.provider == model.provider && session?.model == model.model
                        val shape = RoundedCornerShape(PledRadii.Sm)
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(shape)
                                .background(if (selected) colors.sel else Color.Transparent)
                                .clickable {
                                    onSelectModel(model.provider, model.model)
                                    onDismiss()
                                }
                                .padding(horizontal = 10.dp, vertical = 9.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            ProviderBrandIcon(
                                provider = model.provider,
                                size = 16.dp,
                                tint = if (selected) colors.fgStrong else colors.fgDim,
                            )
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = ModelDisplayFormatter.pickerModelName(model),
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
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                formatContextWindow(model.contextWindow)?.let { ctx ->
                                    Text(
                                        text = ctx,
                                        fontSize = 10.5.sp,
                                        fontFamily = FontFamily.Monospace,
                                        color = colors.fgFaint,
                                    )
                                }
                                if (model.supportsImages) {
                                    Text(
                                        text = "img",
                                        fontSize = 10.sp,
                                        fontFamily = FontFamily.Monospace,
                                        color = colors.fgFaint,
                                    )
                                }
                                if (selected) {
                                    Icon(
                                        imageVector = PledIcons.Check,
                                        contentDescription = "Active",
                                        tint = colors.fgStrong,
                                        modifier = Modifier.size(15.dp),
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ProviderFilterChip(
    label: String,
    provider: String?,
    selected: Boolean,
    onClick: () -> Unit,
) {
    val colors = PledTheme.colors
    val shape = RoundedCornerShape(PledRadii.Sm)
    Row(
        modifier = Modifier
            .height(26.dp)
            .clip(shape)
            .background(if (selected) colors.accent else colors.surface)
            .border(1.dp, if (selected) colors.accent else colors.line, shape)
            .clickable(onClick = onClick)
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        if (provider != null) {
            ProviderBrandIcon(
                provider = provider,
                size = 12.dp,
                tint = if (selected) colors.onAccent else colors.fgDim,
            )
        }
        Text(
            text = label,
            fontSize = 11.5.sp,
            fontFamily = FontFamily.Monospace,
            color = if (selected) colors.onAccent else colors.fgDim,
            maxLines = 1,
        )
    }
}

/**
 * Clean 4-mode permission picker matching Pled Harness desktop (`Build`, `Auto`, `Plan`, `Bypass`).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ModePickerSheet(
    currentMode: String,
    onDismiss: () -> Unit,
    onSelectMode: (String) -> Unit,
) {
    val colors = PledTheme.colors
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        containerColor = colors.raised,
        shape = RoundedCornerShape(topStart = PledRadii.Lg, topEnd = PledRadii.Lg),
        dragHandle = null,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 14.dp, vertical = 14.dp)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                text = "Permission mode",
                fontSize = 14.5.sp,
                fontWeight = FontWeight.SemiBold,
                color = colors.fgStrong,
                modifier = Modifier.padding(horizontal = 2.dp, vertical = 2.dp),
            )
            HorizontalDivider(thickness = 1.dp, color = colors.line)
            PLED_MODES.forEach { spec ->
                val selected = currentMode.equals(spec.id, ignoreCase = true)
                val tint = if (spec.isDanger) colors.red else if (selected) colors.fgStrong else colors.fgDim
                val border = when {
                    selected && spec.isDanger -> colors.red.copy(alpha = 0.55f)
                    selected -> colors.lineStrong
                    else -> colors.line
                }
                val bg = when {
                    selected && spec.isDanger -> colors.redSoft
                    selected -> colors.sel
                    else -> colors.surface
                }
                Surface(
                    color = bg,
                    shape = RoundedCornerShape(PledRadii.Md),
                    border = BorderStroke(1.dp, border),
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable {
                            onSelectMode(spec.id)
                            onDismiss()
                        },
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Icon(
                            imageVector = spec.icon,
                            contentDescription = null,
                            tint = tint,
                            modifier = Modifier.size(16.dp),
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = spec.title,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Medium,
                                color = if (spec.isDanger) colors.red else colors.fgStrong,
                            )
                            Text(
                                text = spec.description,
                                fontSize = 11.5.sp,
                                color = colors.fgDim,
                            )
                        }
                        if (selected) {
                            Icon(
                                imageVector = PledIcons.Check,
                                contentDescription = "Active",
                                tint = tint,
                                modifier = Modifier.size(16.dp),
                            )
                        }
                    }
                }
            }
        }
    }
}

/**
 * Clean reasoning-effort picker mirroring Pled Harness desktop.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun EffortPickerSheet(
    currentEffort: String,
    efforts: List<String>,
    onDismiss: () -> Unit,
    onSelectEffort: (String) -> Unit,
) {
    val colors = PledTheme.colors
    val choices = efforts.ifEmpty { listOf("low", "medium", "high", "xhigh", "max") }
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        containerColor = colors.raised,
        shape = RoundedCornerShape(topStart = PledRadii.Lg, topEnd = PledRadii.Lg),
        dragHandle = null,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 14.dp, vertical = 14.dp)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(
                text = "Reasoning effort",
                fontSize = 14.5.sp,
                fontWeight = FontWeight.SemiBold,
                color = colors.fgStrong,
                modifier = Modifier.padding(horizontal = 2.dp, vertical = 2.dp),
            )
            HorizontalDivider(thickness = 1.dp, color = colors.line)
            choices.forEach { effort ->
                val selected = currentEffort.equals(effort, ignoreCase = true)
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(PledRadii.Sm))
                        .background(if (selected) colors.sel else Color.Transparent)
                        .clickable {
                            onSelectEffort(effort)
                            onDismiss()
                        }
                        .padding(horizontal = 12.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = effort,
                        fontSize = 13.sp,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                        color = if (selected) colors.fgStrong else colors.fg,
                    )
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
