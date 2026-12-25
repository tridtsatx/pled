package sh.pled.rc.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.path
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import sh.pled.rc.ui.theme.PledMarkColors

/**
 * Official woven-blanket Pled mark (`assets/pled-mark.svg`).
 */
@Composable
fun PledMark(
    size: Dp = 28.dp,
    modifier: Modifier = Modifier,
) {
    Canvas(modifier = modifier.size(size)) {
        val s = this.size.minDimension / 256f
        fun rect(x: Float, y: Float, w: Float, h: Float, color: Color) {
            drawRect(
                color = color,
                topLeft = Offset(x * s, y * s),
                size = Size(w * s, h * s),
            )
        }
        drawRoundRect(
            color = PledMarkColors.Moss,
            size = Size(256f * s, 256f * s),
            cornerRadius = CornerRadius(57f * s, 57f * s),
        )
        // Base Leaf layer (with counter hole at 104,88,40,32)
        rect(64f, 56f, 96f, 16f, PledMarkColors.Leaf)
        rect(64f, 72f, 40f, 64f, PledMarkColors.Leaf)
        rect(144f, 72f, 40f, 64f, PledMarkColors.Leaf)
        rect(104f, 120f, 40f, 16f, PledMarkColors.Leaf)
        rect(64f, 136f, 104f, 16f, PledMarkColors.Leaf)
        rect(64f, 152f, 40f, 48f, PledMarkColors.Leaf)
        // Fringe
        rect(64f, 200f, 8f, 8f, PledMarkColors.Leaf)
        rect(80f, 200f, 8f, 16f, PledMarkColors.Leaf)
        rect(96f, 200f, 8f, 8f, PledMarkColors.Leaf)
        // Sage weave layer
        rect(64f, 56f, 40f, 32f, PledMarkColors.Sage)
        rect(144f, 72f, 40f, 16f, PledMarkColors.Sage)
        rect(160f, 88f, 24f, 16f, PledMarkColors.Sage)
        rect(104f, 120f, 32f, 32f, PledMarkColors.Sage)
        rect(64f, 152f, 40f, 32f, PledMarkColors.Sage)
        // Wool highlight layer
        rect(64f, 104f, 40f, 16f, PledMarkColors.Wool)
        rect(136f, 56f, 16f, 32f, PledMarkColors.Wool)
        rect(152f, 120f, 16f, 16f, PledMarkColors.Wool)
        rect(80f, 136f, 16f, 16f, PledMarkColors.Wool)
        rect(80f, 184f, 16f, 16f, PledMarkColors.Wool)
    }
}

/**
 * Compact `1.5–1.6f`-stroke vector icons matching Pled Harness GUI chrome
 * without pulling `material-icons-extended`.
 */
object PledIcons {

    private fun strokeIcon(
        name: String,
        strokeWidth: Float = 1.6f,
        block: androidx.compose.ui.graphics.vector.PathBuilder.() -> Unit,
    ): ImageVector = ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f).apply {
        path(
            fill = null,
            stroke = SolidColor(Color.White),
            strokeLineWidth = strokeWidth,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round,
            pathBuilder = block,
        )
    }.build()

    val SidebarLeft: ImageVector by lazy {
        strokeIcon("SidebarLeft") {
            moveTo(3.5f, 5f); lineTo(20.5f, 5f); lineTo(20.5f, 19f); lineTo(3.5f, 19f); close()
            moveTo(9f, 5f); lineTo(9f, 19f)
        }
    }

    val ChevronRight: ImageVector by lazy {
        strokeIcon("ChevronRight", 1.8f) {
            moveTo(9f, 6.5f); lineTo(15f, 12f); lineTo(9f, 17.5f)
        }
    }

    val ChevronDown: ImageVector by lazy {
        strokeIcon("ChevronDown", 1.8f) {
            moveTo(6.5f, 9f); lineTo(12f, 15f); lineTo(17.5f, 9f)
        }
    }

    val Check: ImageVector by lazy {
        strokeIcon("Check", 2.0f) {
            moveTo(5f, 12.5f); lineTo(9.5f, 17f); lineTo(19f, 7.5f)
        }
    }

    val CloseX: ImageVector by lazy {
        strokeIcon("CloseX", 1.9f) {
            moveTo(6.5f, 6.5f); lineTo(17.5f, 17.5f)
            moveTo(17.5f, 6.5f); lineTo(6.5f, 17.5f)
        }
    }

    val Plus: ImageVector by lazy {
        strokeIcon("Plus", 1.8f) {
            moveTo(12f, 5f); lineTo(12f, 19f)
            moveTo(5f, 12f); lineTo(19f, 12f)
        }
    }

    val Search: ImageVector by lazy {
        strokeIcon("Search", 1.6f) {
            moveTo(11f, 4.5f)
            curveTo(14.59f, 4.5f, 17.5f, 7.41f, 17.5f, 11f)
            curveTo(17.5f, 14.59f, 14.59f, 17.5f, 11f, 17.5f)
            curveTo(7.41f, 17.5f, 4.5f, 14.59f, 4.5f, 11f)
            curveTo(4.5f, 7.41f, 7.41f, 4.5f, 11f, 4.5f)
            close()
            moveTo(15.8f, 15.8f); lineTo(19.5f, 19.5f)
        }
    }

    val Settings: ImageVector by lazy {
        strokeIcon("Settings", 1.55f) {
            // Unmistakable hexagonal nut/gear silhouette with inner hole (distinct from Sun)
            moveTo(9.8f, 3.5f); lineTo(14.2f, 3.5f); lineTo(14.9f, 5.9f)
            lineTo(17.1f, 7.1f); lineTo(19.5f, 6.4f); lineTo(21.2f, 9.4f)
            lineTo(19.4f, 11.2f); lineTo(19.4f, 12.8f); lineTo(21.2f, 14.6f)
            lineTo(19.5f, 17.6f); lineTo(17.1f, 16.9f); lineTo(14.9f, 18.1f)
            lineTo(14.2f, 20.5f); lineTo(9.8f, 20.5f); lineTo(9.1f, 18.1f)
            lineTo(6.9f, 16.9f); lineTo(4.5f, 17.6f); lineTo(2.8f, 14.6f)
            lineTo(4.6f, 12.8f); lineTo(4.6f, 11.2f); lineTo(2.8f, 9.4f)
            lineTo(4.5f, 6.4f); lineTo(6.9f, 7.1f); lineTo(9.1f, 5.9f)
            close()
            moveTo(12f, 9f)
            curveTo(13.66f, 9f, 15f, 10.34f, 15f, 12f)
            curveTo(15f, 13.66f, 13.66f, 15f, 12f, 15f)
            curveTo(10.34f, 15f, 9f, 13.66f, 9f, 12f)
            curveTo(9f, 10.34f, 10.34f, 9f, 12f, 9f)
            close()
        }
    }

    val Sun: ImageVector by lazy {
        strokeIcon("Sun", 1.6f) {
            moveTo(12f, 8.2f)
            curveTo(14.1f, 8.2f, 15.8f, 9.9f, 15.8f, 12f)
            curveTo(15.8f, 14.1f, 14.1f, 15.8f, 12f, 15.8f)
            curveTo(9.9f, 15.8f, 8.2f, 14.1f, 8.2f, 12f)
            curveTo(8.2f, 9.9f, 9.9f, 8.2f, 12f, 8.2f)
            close()
            moveTo(12f, 3f); lineTo(12f, 5f)
            moveTo(12f, 19f); lineTo(12f, 21f)
            moveTo(3f, 12f); lineTo(5f, 12f)
            moveTo(19f, 12f); lineTo(21f, 12f)
            moveTo(5.6f, 5.6f); lineTo(7.05f, 7.05f)
            moveTo(16.95f, 16.95f); lineTo(18.4f, 18.4f)
            moveTo(18.4f, 5.6f); lineTo(16.95f, 7.05f)
            moveTo(7.05f, 16.95f); lineTo(5.6f, 18.4f)
        }
    }

    val Moon: ImageVector by lazy {
        strokeIcon("Moon", 1.6f) {
            moveTo(19f, 14.5f)
            curveTo(17.9f, 15.1f, 16.6f, 15.4f, 15.2f, 15.4f)
            curveTo(10.9f, 15.4f, 7.6f, 12.1f, 7.6f, 7.8f)
            curveTo(7.6f, 6.4f, 7.9f, 5.1f, 8.5f, 4f)
            curveTo(5.6f, 5.2f, 3.6f, 8.1f, 3.6f, 11.4f)
            curveTo(3.6f, 15.9f, 7.2f, 19.5f, 11.7f, 19.5f)
            curveTo(15.1f, 19.5f, 17.9f, 17.4f, 19f, 14.5f)
            close()
        }
    }

    val EnterArrow: ImageVector by lazy {
        // Exact match for crates/pled-harness-gui/src/icons/arrows.rs::enter_icon (↵)
        strokeIcon("EnterArrow", 1.9f) {
            moveTo(18.2f, 5.5f); lineTo(18.2f, 13.8f); lineTo(5.8f, 13.8f)
            moveTo(9.6f, 10.0f); lineTo(5.8f, 13.8f); lineTo(9.6f, 17.6f)
        }
    }

    val Wrench: ImageVector by lazy {
        // Exact match for icons/objects.rs::tool_icon (Build mode)
        strokeIcon("Wrench", 1.55f) {
            moveTo(13.9f, 3.8f); lineTo(12.5f, 6.7f); lineTo(14.9f, 9.1f)
            lineTo(17.3f, 11.5f); lineTo(20.2f, 10.1f); lineTo(19.2f, 13.0f)
            lineTo(14.4f, 13.0f); lineTo(6.7f, 20.2f); lineTo(3.8f, 17.3f)
            lineTo(11.0f, 9.6f); lineTo(11.0f, 4.8f); close()
        }
    }

    val Bolt: ImageVector by lazy {
        // Exact match for icons/objects.rs::bolt_icon (Auto mode)
        strokeIcon("Bolt", 1.55f) {
            moveTo(13.4f, 3.4f); lineTo(5.8f, 13.0f); lineTo(11.5f, 13.0f)
            lineTo(10.6f, 20.6f); lineTo(18.2f, 11.0f); lineTo(12.5f, 11.0f); close()
        }
    }

    val Eye: ImageVector by lazy {
        // Exact match for icons/objects.rs::eye_icon (Plan mode)
        strokeIcon("Eye", 1.55f) {
            moveTo(3.4f, 12f)
            curveTo(6.6f, 7.0f, 17.4f, 7.0f, 20.6f, 12f)
            curveTo(17.4f, 17.0f, 6.6f, 17.0f, 3.4f, 12f)
            close()
            moveTo(12f, 9.4f)
            curveTo(13.44f, 9.4f, 14.6f, 10.56f, 14.6f, 12f)
            curveTo(14.6f, 13.44f, 13.44f, 14.6f, 12f, 14.6f)
            curveTo(10.56f, 14.6f, 9.4f, 13.44f, 9.4f, 12f)
            curveTo(9.4f, 10.56f, 10.56f, 9.4f, 12f, 9.4f)
            close()
        }
    }

    val AlertTriangle: ImageVector by lazy {
        // Exact match for icons/status.rs::alert_triangle_icon (Bypass mode)
        strokeIcon("AlertTriangle", 1.6f) {
            moveTo(12f, 3.8f); lineTo(20.6f, 19.7f); lineTo(3.4f, 19.7f); close()
            moveTo(12f, 9.6f); lineTo(12f, 14.1f)
            moveTo(12f, 16.9f); lineTo(12f, 17.1f)
        }
    }

    val Cloud: ImageVector by lazy {
        // Fallback provider icon matching icons/objects.rs::cloud_icon
        strokeIcon("Cloud", 1.55f) {
            moveTo(6.2f, 17.8f); lineTo(17.8f, 17.8f)
            curveTo(20.4f, 17.8f, 22.0f, 16.0f, 22.0f, 13.9f)
            curveTo(22.0f, 11.9f, 20.5f, 10.3f, 18.5f, 10.1f)
            curveTo(18.0f, 7.0f, 15.5f, 4.8f, 12.3f, 4.8f)
            curveTo(9.3f, 4.8f, 6.9f, 6.9f, 6.3f, 9.8f)
            curveTo(4.3f, 10.1f, 2.8f, 11.8f, 2.8f, 13.9f)
            curveTo(2.8f, 16.1f, 4.4f, 17.8f, 6.2f, 17.8f)
            close()
        }
    }

    val ArrowDown: ImageVector by lazy {
        strokeIcon("ArrowDown", 1.9f) {
            moveTo(12f, 5.5f); lineTo(12f, 18.5f)
            moveTo(6.5f, 13f); lineTo(12f, 18.5f); lineTo(17.5f, 13f)
        }
    }

    val Copy: ImageVector by lazy {
        strokeIcon("Copy", 1.6f) {
            moveTo(9f, 9f); lineTo(19f, 9f); lineTo(19f, 20f); lineTo(9f, 20f); close()
            moveTo(5f, 15f); lineTo(5f, 4f); lineTo(15f, 4f)
        }
    }

    val Stop: ImageVector by lazy {
        ImageVector.Builder("Stop", 24.dp, 24.dp, 24f, 24f).apply {
            path(
                fill = SolidColor(Color.White),
                pathFillType = PathFillType.NonZero,
            ) {
                moveTo(6.5f, 6.5f); lineTo(17.5f, 6.5f); lineTo(17.5f, 17.5f); lineTo(6.5f, 17.5f); close()
            }
        }.build()
    }

    val Attach: ImageVector by lazy {
        strokeIcon("Attach", 1.6f) {
            moveTo(21.4f, 11.1f)
            lineTo(12.2f, 20.3f)
            curveTo(9.8f, 22.7f, 5.9f, 22.7f, 3.5f, 20.3f)
            curveTo(1.1f, 17.9f, 1.1f, 14.0f, 3.5f, 11.6f)
            lineTo(12.7f, 2.4f)
            curveTo(14.3f, 0.8f, 16.9f, 0.8f, 18.5f, 2.4f)
            curveTo(20.1f, 4.0f, 20.1f, 6.6f, 18.5f, 8.2f)
            lineTo(9.3f, 17.4f)
            curveTo(8.5f, 18.2f, 7.2f, 18.2f, 6.4f, 17.4f)
            curveTo(5.6f, 16.6f, 5.6f, 15.3f, 6.4f, 14.5f)
            lineTo(14.8f, 6.1f)
        }
    }

    val QrScan: ImageVector by lazy {
        strokeIcon("QrScan", 1.7f) {
            moveTo(3.5f, 8f); lineTo(3.5f, 4f); lineTo(7.5f, 4f)
            moveTo(16.5f, 4f); lineTo(20.5f, 4f); lineTo(20.5f, 8f)
            moveTo(20.5f, 16f); lineTo(20.5f, 20f); lineTo(16.5f, 20f)
            moveTo(7.5f, 20f); lineTo(3.5f, 20f); lineTo(3.5f, 16f)
            moveTo(7f, 12f); lineTo(17f, 12f)
        }
    }

    val Branch: ImageVector by lazy {
        strokeIcon("Branch", 1.6f) {
            moveTo(7f, 5f); lineTo(7f, 19f)
            moveTo(17f, 7f); curveTo(17f, 11f, 7f, 11f, 7f, 15f)
            moveTo(5f, 5f); lineTo(9f, 5f)
            moveTo(5f, 19f); lineTo(9f, 19f)
            moveTo(15f, 6f); lineTo(19f, 6f)
        }
    }

    val Terminal: ImageVector by lazy {
        strokeIcon("Terminal", 1.6f) {
            moveTo(3.5f, 5.5f); lineTo(20.5f, 5.5f); lineTo(20.5f, 18.5f); lineTo(3.5f, 18.5f); close()
            moveTo(7.5f, 9.8f); lineTo(10.7f, 12.2f); lineTo(7.5f, 14.6f)
            moveTo(12.5f, 14.6f); lineTo(16.5f, 14.6f)
        }
    }

    val Host: ImageVector by lazy {
        strokeIcon("Host", 1.6f) {
            moveTo(4f, 5f); lineTo(20f, 5f); lineTo(20f, 10f); lineTo(4f, 10f); close()
            moveTo(4f, 14f); lineTo(20f, 14f); lineTo(20f, 19f); lineTo(4f, 19f); close()
            moveTo(7.5f, 7.5f); lineTo(7.6f, 7.5f)
            moveTo(7.5f, 16.5f); lineTo(7.6f, 16.5f)
        }
    }

    val Folder: ImageVector by lazy {
        strokeIcon("Folder", 1.55f) {
            moveTo(3f, 6f); lineTo(9f, 6f); lineTo(11f, 8.5f); lineTo(21f, 8.5f)
            lineTo(21f, 19f); lineTo(3f, 19f); close()
        }
    }

    val MoreHoriz: ImageVector by lazy {
        ImageVector.Builder("MoreHoriz", 24.dp, 24.dp, 24f, 24f).apply {
            path(fill = SolidColor(Color.White)) {
                moveTo(5.5f, 12f); lineTo(5.5f, 12f)
                moveTo(4.2f, 12f)
                curveTo(4.2f, 11.28f, 4.78f, 10.7f, 5.5f, 10.7f)
                curveTo(6.22f, 10.7f, 6.8f, 11.28f, 6.8f, 12f)
                curveTo(6.8f, 12.72f, 6.22f, 13.3f, 5.5f, 13.3f)
                curveTo(4.78f, 13.3f, 4.2f, 12.72f, 4.2f, 12f)
                close()
                moveTo(10.7f, 12f)
                curveTo(10.7f, 11.28f, 11.28f, 10.7f, 12f, 10.7f)
                curveTo(12.72f, 10.7f, 13.3f, 11.28f, 13.3f, 12f)
                curveTo(13.3f, 12.72f, 12.72f, 13.3f, 12f, 13.3f)
                curveTo(11.28f, 13.3f, 10.7f, 12.72f, 10.7f, 12f)
                close()
                moveTo(17.2f, 12f)
                curveTo(17.2f, 11.28f, 17.78f, 10.7f, 18.5f, 10.7f)
                curveTo(19.22f, 10.7f, 19.8f, 11.28f, 19.8f, 12f)
                curveTo(19.8f, 12.72f, 19.22f, 13.3f, 18.5f, 13.3f)
                curveTo(17.78f, 13.3f, 17.2f, 12.72f, 17.2f, 12f)
                close()
            }
        }.build()
    }

    val Pin: ImageVector by lazy {
        strokeIcon("Pin", 1.55f) {
            moveTo(9f, 4f); lineTo(15f, 4f); lineTo(14f, 10f); lineTo(17f, 13f)
            lineTo(7f, 13f); lineTo(10f, 10f); close()
            moveTo(12f, 13f); lineTo(12f, 20f)
        }
    }

    val Shield: ImageVector by lazy {
        strokeIcon("Shield", 1.6f) {
            moveTo(12f, 3.5f); lineTo(19f, 6.5f); lineTo(19f, 12f)
            curveTo(19f, 16.5f, 15.8f, 19.4f, 12f, 20.8f)
            curveTo(8.2f, 19.4f, 5f, 16.5f, 5f, 12f)
            lineTo(5f, 6.5f); close()
        }
    }

    val ToolGlyph: ImageVector by lazy {
        strokeIcon("ToolGlyph", 1.6f) {
            moveTo(4f, 6f); lineTo(20f, 6f); lineTo(20f, 18f); lineTo(4f, 18f); close()
            moveTo(8f, 10f); lineTo(16f, 10f)
            moveTo(8f, 14f); lineTo(13f, 14f)
        }
    }

    val Trash: ImageVector by lazy {
        strokeIcon("Trash", 1.55f) {
            moveTo(5f, 7f); lineTo(19f, 7f)
            moveTo(9f, 7f); lineTo(9f, 4.5f); lineTo(15f, 4.5f); lineTo(15f, 7f)
            moveTo(7f, 7f); lineTo(8f, 19.5f); lineTo(16f, 19.5f); lineTo(17f, 7f)
        }
    }

    val Refresh: ImageVector by lazy {
        strokeIcon("Refresh", 1.6f) {
            moveTo(19f, 12f)
            curveTo(19f, 15.87f, 15.87f, 19f, 12f, 19f)
            curveTo(8.13f, 19f, 5f, 15.87f, 5f, 12f)
            curveTo(5f, 8.13f, 8.13f, 5f, 12f, 5f)
            curveTo(14.5f, 5f, 16.7f, 6.3f, 17.95f, 8.3f)
            moveTo(18.5f, 4.5f); lineTo(18.2f, 8.6f); lineTo(14.2f, 8.3f)
        }
    }

    val BackArrow: ImageVector by lazy {
        strokeIcon("BackArrow", 1.8f) {
            moveTo(18.5f, 12f); lineTo(5.5f, 12f)
            moveTo(11f, 6.5f); lineTo(5.5f, 12f); lineTo(11f, 17.5f)
        }
    }
}
