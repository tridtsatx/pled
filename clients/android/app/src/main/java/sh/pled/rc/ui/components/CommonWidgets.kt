package sh.pled.rc.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import sh.pled.rc.data.ConnectionBadgeKind
import sh.pled.rc.data.ConnectionUiState
import sh.pled.rc.data.ModelDisplayFormatter
import sh.pled.rc.data.ModelUiState
import sh.pled.rc.data.SessionUiState
import sh.pled.rc.ui.theme.PledRadii
import sh.pled.rc.ui.theme.PledTheme

/**
 * Quiet flat 46dp top chrome bar mirroring `crates/pled-harness-gui/src/shell/topbar.rs`:
 * `bg` surface, `1dp` bottom `line` hairline, optional `project / title` breadcrumb.
 */
@Composable
fun PledTopBar(
    title: String,
    project: String? = null,
    subtitle: String? = null,
    leadingIcon: ImageVector = PledIcons.SidebarLeft,
    leadingContentDescription: String = "Open sidebar",
    leadingActive: Boolean = false,
    onLeadingClick: () -> Unit,
    modifier: Modifier = Modifier,
    actions: @Composable RowScope.() -> Unit = {},
) {
    val colors = PledTheme.colors
    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(colors.bg)
            .statusBarsPadding(),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(46.dp)
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            PledIconButton(
                icon = leadingIcon,
                contentDescription = leadingContentDescription,
                active = leadingActive,
                onClick = onLeadingClick,
            )

            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.Center,
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                ) {
                    if (!project.isNullOrBlank()) {
                        Text(
                            text = project,
                            fontSize = 12.5.sp,
                            color = colors.fgDim,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = "/",
                            fontSize = 12.5.sp,
                            color = colors.fgFaint,
                        )
                    }
                    Text(
                        text = title,
                        fontSize = 13.5.sp,
                        fontWeight = FontWeight.Medium,
                        color = colors.fgStrong,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                }
                if (!subtitle.isNullOrBlank()) {
                    Text(
                        text = subtitle,
                        fontSize = 11.sp,
                        fontFamily = FontFamily.Monospace,
                        color = colors.fgFaint,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }

            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(2.dp),
                content = actions,
            )
        }
        HorizontalDivider(thickness = 1.dp, color = colors.line)
    }
}

@Composable
fun PledIconButton(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    size: Dp = 32.dp,
    iconSize: Dp = 17.dp,
    active: Boolean = false,
    tint: Color = if (active) PledTheme.colors.fgStrong else PledTheme.colors.fgDim,
) {
    val colors = PledTheme.colors
    val shape = PledRadii.ShapeSm
    Box(
        modifier = modifier
            .size(size)
            .clip(shape)
            .background(if (active) colors.sel else Color.Transparent)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = contentDescription,
            tint = tint,
            modifier = Modifier.size(iconSize),
        )
    }
}

@Composable
fun PledPrimaryButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    leadingIcon: ImageVector? = null,
    height: Dp = 36.dp,
    compact: Boolean = false,
) {
    val colors = PledTheme.colors
    val shape = PledRadii.ShapeMd
    val bg = if (enabled) colors.accent else colors.hover
    val fg = if (enabled) colors.onAccent else colors.fgFaint
    Row(
        modifier = modifier
            .height(height)
            .clip(shape)
            .background(bg)
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = if (compact) 10.dp else 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        if (leadingIcon != null) {
            Icon(
                imageVector = leadingIcon,
                contentDescription = null,
                tint = fg,
                modifier = Modifier.size(if (compact) 14.dp else 16.dp),
            )
            Spacer(Modifier.width(6.dp))
        }
        Text(
            text = text,
            fontSize = if (compact) 12.sp else 13.sp,
            fontWeight = FontWeight.Medium,
            color = fg,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun PledSecondaryButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    leadingIcon: ImageVector? = null,
    tint: Color = PledTheme.colors.fgStrong,
    borderColor: Color = PledTheme.colors.lineStrong,
    bgColor: Color = PledTheme.colors.surface2,
    height: Dp = 36.dp,
    compact: Boolean = false,
) {
    val colors = PledTheme.colors
    val shape = PledRadii.ShapeMd
    val actualFg = if (enabled) tint else colors.fgFaint
    val actualBorder = if (enabled) borderColor else colors.line
    Row(
        modifier = modifier
            .height(height)
            .clip(shape)
            .background(bgColor)
            .border(1.dp, actualBorder, shape)
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = if (compact) 10.dp else 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        if (leadingIcon != null) {
            Icon(
                imageVector = leadingIcon,
                contentDescription = null,
                tint = actualFg,
                modifier = Modifier.size(if (compact) 14.dp else 16.dp),
            )
            Spacer(Modifier.width(6.dp))
        }
        Text(
            text = text,
            fontSize = if (compact) 12.sp else 13.sp,
            fontWeight = FontWeight.Medium,
            color = actualFg,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun PledChip(
    text: String,
    modifier: Modifier = Modifier,
    fg: Color = PledTheme.colors.fgDim,
    bg: Color = Color.Transparent,
    border: Color = PledTheme.colors.line,
    monospace: Boolean = false,
    onClick: (() -> Unit)? = null,
) {
    val shape = PledRadii.ShapeSm
    val base = modifier
        .clip(shape)
        .background(bg)
        .border(1.dp, border, shape)
    val clickableMod = if (onClick != null) base.clickable(onClick = onClick) else base
    Box(
        modifier = clickableMod.padding(horizontal = 7.dp, vertical = 2.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = text,
            fontSize = 11.sp,
            lineHeight = 14.sp,
            fontFamily = if (monospace) FontFamily.Monospace else FontFamily.Default,
            color = fg,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun PledTextField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    singleLine: Boolean = true,
    minHeight: Dp = 36.dp,
    maxLines: Int = if (singleLine) 1 else 6,
    monospace: Boolean = false,
    leadingIcon: ImageVector? = null,
    trailing: (@Composable () -> Unit)? = null,
    visualTransformation: VisualTransformation = VisualTransformation.None,
) {
    val colors = PledTheme.colors
    val shape = PledRadii.ShapeSm
    val textStyle = TextStyle(
        color = colors.fgStrong,
        fontSize = if (monospace) 12.sp else 13.5.sp,
        lineHeight = if (monospace) 17.sp else 19.sp,
        fontFamily = if (monospace) FontFamily.Monospace else FontFamily.Default,
    )
    BasicTextField(
        value = value,
        onValueChange = onValueChange,
        singleLine = singleLine,
        maxLines = maxLines,
        textStyle = textStyle,
        cursorBrush = SolidColor(colors.accent),
        visualTransformation = visualTransformation,
        interactionSource = remember { MutableInteractionSource() },
        decorationBox = { inner ->
            Row(
                modifier = modifier
                    .fillMaxWidth()
                    .heightIn(min = minHeight)
                    .clip(shape)
                    .background(colors.surface2)
                    .border(1.dp, colors.line, shape)
                    .padding(horizontal = 10.dp, vertical = 8.dp),
                verticalAlignment = if (singleLine) Alignment.CenterVertically else Alignment.Top,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (leadingIcon != null) {
                    Icon(
                        imageVector = leadingIcon,
                        contentDescription = null,
                        tint = colors.fgFaint,
                        modifier = Modifier.size(15.dp),
                    )
                }
                Box(modifier = Modifier.weight(1f)) {
                    if (value.isEmpty()) {
                        Text(
                            text = placeholder,
                            style = textStyle.copy(color = colors.fgFaint),
                            maxLines = maxLines,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    inner()
                }
                trailing?.invoke()
            }
        },
    )
}

@Composable
fun connectionDotColor(kind: ConnectionBadgeKind): Color {
    val colors = PledTheme.colors
    return when (kind) {
        ConnectionBadgeKind.CONNECTED -> colors.green
        ConnectionBadgeKind.CONNECTING,
        ConnectionBadgeKind.RECONNECTING,
        -> colors.yellow
        ConnectionBadgeKind.DISCONNECTED -> colors.fgFaint
    }
}

@Composable
fun ConnectionStatusDot(
    kind: ConnectionBadgeKind,
    modifier: Modifier = Modifier,
    size: Dp = 7.dp,
) {
    Box(
        modifier = modifier
            .size(size)
            .clip(CircleShape)
            .background(connectionDotColor(kind)),
    )
}

@Composable
fun ConnectionStatusPill(
    connection: ConnectionUiState,
    modifier: Modifier = Modifier,
) {
    val colors = PledTheme.colors
    val dotColor = connectionDotColor(connection.kind)
    val shape = RoundedCornerShape(PledRadii.Sm)
    Row(
        modifier = modifier
            .clip(shape)
            .background(colors.surface)
            .border(1.dp, colors.line, shape)
            .padding(horizontal = 8.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            modifier = Modifier
                .size(6.dp)
                .clip(CircleShape)
                .background(dotColor),
        )
        Text(
            text = connection.label,
            style = MaterialTheme.typography.labelSmall,
            color = colors.fgDim,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun EndpointKindBadge(
    label: String,
    isLoopback: Boolean,
    modifier: Modifier = Modifier,
) {
    val colors = PledTheme.colors
    PledChip(
        text = label,
        modifier = modifier,
        fg = if (isLoopback) colors.yellow else colors.fgDim,
        bg = if (isLoopback) colors.yellowSoft else colors.surface2,
        border = if (isLoopback) colors.yellow.copy(alpha = 0.28f) else colors.line,
        monospace = true,
    )
}

@Composable
fun PledFloatingToast(
    message: String,
    isError: Boolean,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = PledTheme.colors
    val accent = if (isError) colors.red else colors.green
    val badgeBg = if (isError) colors.redSoft else colors.greenSoft
    val border = colors.lineStrong.copy(alpha = 0.72f)
    val badgeIcon = if (isError) PledIcons.CloseX else PledIcons.Check
    Surface(
        modifier = modifier
            .widthIn(min = 200.dp, max = 340.dp)
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = onDismiss,
            ),
        color = colors.raised,
        shape = RoundedCornerShape(PledRadii.Md),
        border = BorderStroke(1.dp, border),
        shadowElevation = 8.dp,
    ) {
        Row(
            modifier = Modifier.padding(start = 10.dp, end = 6.dp, top = 7.dp, bottom = 7.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(22.dp)
                    .clip(PledRadii.ShapeSm)
                    .background(badgeBg),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = badgeIcon,
                    contentDescription = null,
                    tint = accent,
                    modifier = Modifier.size(12.dp),
                )
            }
            Text(
                text = message,
                modifier = Modifier.weight(1f, fill = false),
                style = MaterialTheme.typography.bodySmall.copy(fontWeight = FontWeight.Medium),
                color = colors.fgStrong,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            PledIconButton(
                icon = PledIcons.CloseX,
                contentDescription = "Dismiss notification",
                onClick = onDismiss,
                size = 24.dp,
                iconSize = 13.dp,
                tint = colors.fgDim,
            )
        }
    }
}

@Composable
fun ErrorBanner(
    message: String,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = PledTheme.colors
    Surface(
        modifier = modifier.fillMaxWidth(),
        color = colors.redSoft,
        shape = RoundedCornerShape(PledRadii.Md),
        border = BorderStroke(1.dp, colors.red.copy(alpha = 0.35f)),
    ) {
        Row(
            modifier = Modifier.padding(start = 10.dp, top = 7.dp, bottom = 7.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                modifier = Modifier
                    .width(2.dp)
                    .height(16.dp)
                    .background(colors.red),
            )
            Text(
                text = message,
                modifier = Modifier.weight(1f),
                style = MaterialTheme.typography.bodySmall,
                color = colors.fgStrong,
            )
            PledIconButton(
                icon = PledIcons.CloseX,
                contentDescription = "Dismiss error",
                onClick = onDismiss,
                size = 26.dp,
                iconSize = 14.dp,
                tint = colors.fgDim,
            )
        }
    }
}

@Composable
fun NoticeBanner(
    message: String,
    isWarning: Boolean = false,
    onDismiss: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    val colors = PledTheme.colors
    val bg = if (isWarning) colors.yellowSoft else colors.surface
    val border = if (isWarning) colors.yellow.copy(alpha = 0.30f) else colors.line
    val barColor = if (isWarning) colors.yellow else colors.lineStrong
    val textColor = if (isWarning) colors.yellow else colors.fg
    Surface(
        modifier = modifier.fillMaxWidth(),
        color = bg,
        shape = RoundedCornerShape(PledRadii.Md),
        border = BorderStroke(1.dp, border),
    ) {
        Row(
            modifier = Modifier.padding(start = 10.dp, top = 7.dp, bottom = 7.dp, end = if (onDismiss != null) 4.dp else 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                modifier = Modifier
                    .width(2.dp)
                    .height(16.dp)
                    .background(barColor),
            )
            Text(
                text = message,
                modifier = Modifier.weight(1f),
                style = MaterialTheme.typography.bodySmall.copy(
                    fontFamily = if (isWarning) FontFamily.Monospace else FontFamily.Default,
                ),
                color = textColor,
            )
            if (onDismiss != null) {
                PledIconButton(
                    icon = PledIcons.CloseX,
                    contentDescription = "Dismiss",
                    onClick = onDismiss,
                    size = 26.dp,
                    iconSize = 14.dp,
                    tint = colors.fgDim,
                )
            }
        }
    }
}

@Composable
fun EmptyStateCard(
    title: String,
    body: String,
    modifier: Modifier = Modifier,
) {
    val colors = PledTheme.colors
    Surface(
        modifier = modifier.fillMaxWidth(),
        color = colors.surface,
        shape = RoundedCornerShape(PledRadii.Md),
        border = BorderStroke(1.dp, colors.line),
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 20.dp, vertical = 22.dp),
            horizontalAlignment = Alignment.Start,
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleMedium,
                color = colors.fgStrong,
            )
            Text(
                text = body,
                style = MaterialTheme.typography.bodySmall,
                color = colors.fgDim,
            )
        }
    }
}

/**
 * Exact 10-frame 2x3 braille "snake" spinner mirroring
 * `crates/pled-harness-gui/src/widgets/activity.rs`.
 */
private val BRAILLE_DOT_FRAMES = intArrayOf(
    0x0B, 0x19, 0x39, 0x38, 0x3C, 0x34, 0x26, 0x27, 0x07, 0x0F,
)

@Composable
fun PledBrailleSpinner(
    modifier: Modifier = Modifier,
    color: Color = PledTheme.colors.fgDim,
    size: Dp = 13.dp,
    live: Boolean = true,
) {
    var frame by remember(live) { mutableIntStateOf(0) }
    LaunchedEffect(live) {
        if (!live) {
            frame = 0
            return@LaunchedEffect
        }
        while (true) {
            delay(100L)
            frame = (frame + 1) % BRAILLE_DOT_FRAMES.size
        }
    }
    Canvas(modifier = modifier.size(size)) {
        val mask = BRAILLE_DOT_FRAMES[frame]
        val w = this.size.width
        val h = this.size.height
        val pitch = minOf(w / 2f, h / 3f)
        val radius = (pitch * 0.62f) * 0.5f
        val ox = (w - pitch * 2f) * 0.5f + pitch * 0.5f
        val oy = (h - pitch * 3f) * 0.5f + pitch * 0.5f
        for (bit in 0 until 6) {
            if ((mask and (1 shl bit)) != 0) {
                val col = bit / 3
                val row = bit % 3
                drawCircle(
                    color = color,
                    radius = radius,
                    center = Offset(ox + col * pitch, oy + row * pitch),
                )
            }
        }
    }
}

fun formatRelativeAge(updatedAtMs: Long, nowMs: Long = System.currentTimeMillis()): String {
    if (updatedAtMs <= 0L) return ""
    val diffSec = ((nowMs - updatedAtMs).coerceAtLeast(0L)) / 1000L
    return when {
        diffSec < 60 -> "now"
        diffSec < 3600 -> "${diffSec / 60}m"
        diffSec < 86_400 -> "${diffSec / 3600}h"
        else -> "${diffSec / 86_400}d"
    }
}

/**
 * Compact session metadata line in canonical order:
 * `branch · [provider icon] Pretty Model · effort · permission mode`.
 */
@Composable
fun SessionMetaRow(
    session: SessionUiState,
    models: List<ModelUiState>,
    modifier: Modifier = Modifier,
) {
    val colors = PledTheme.colors
    val branch = session.gitBranch?.trim()?.takeIf { it.isNotEmpty() }
    val prettyModel = remember(session.provider, session.model, models) {
        ModelDisplayFormatter.compactModelName(session.provider, session.model, models)
    }
    val effort = session.effort.trim()
    val mode = session.mode.trim()
    if (branch == null && prettyModel.isEmpty() && effort.isEmpty() && mode.isEmpty()) {
        return
    }

    var hasPreceding = false
    Row(
        modifier = modifier,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        if (branch != null) {
            val suffix = if (session.gitDirty == true) "*" else ""
            Text(
                text = "$branch$suffix",
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = if (session.gitDirty == true) colors.yellow else colors.green,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.widthIn(max = 96.dp),
            )
            hasPreceding = true
        }
        if (prettyModel.isNotEmpty()) {
            if (hasPreceding) MetaDot(colors.fgFaint)
            Row(
                modifier = Modifier.weight(1f, fill = false),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                ProviderBrandIcon(
                    provider = session.provider,
                    size = 12.dp,
                    tint = colors.fgDim,
                )
                Text(
                    text = prettyModel,
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.Medium,
                    color = colors.fgDim,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            hasPreceding = true
        }
        if (effort.isNotEmpty()) {
            if (hasPreceding) MetaDot(colors.fgFaint)
            Text(
                text = effort,
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = colors.fgFaint,
                maxLines = 1,
                softWrap = false,
            )
            hasPreceding = true
        }
        if (mode.isNotEmpty()) {
            if (hasPreceding) MetaDot(colors.fgFaint)
            val isBypass = mode.equals("bypass", ignoreCase = true)
            Text(
                text = mode,
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = if (isBypass) colors.red else colors.fgFaint,
                maxLines = 1,
                softWrap = false,
            )
        }
    }
}

@Composable
private fun MetaDot(color: Color) {
    Text(
        text = "·",
        fontSize = 11.sp,
        color = color,
        maxLines = 1,
        softWrap = false,
    )
}
