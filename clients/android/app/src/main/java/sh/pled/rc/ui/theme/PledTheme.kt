package sh.pled.rc.ui.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import sh.pled.rc.data.AppVisualSettings

/**
 * Exact design tokens from `crates/pled-harness-gui/src/theme/builtins.rs`
 * (neutral monochrome dark default and light variant). Strictly neutral gray
 * for all surfaces, borders, text, and primary chrome.
 */
@Immutable
data class PledPalette(
    val isDark: Boolean,
    val bg: Color,
    val bgSide: Color,
    val surface: Color,
    val surface2: Color,
    val raised: Color,
    val hover: Color,
    val sel: Color,
    val line: Color,
    val lineStrong: Color,
    val fg: Color,
    val fgStrong: Color,
    val fgDim: Color,
    val fgFaint: Color,
    val accent: Color,
    val accentText: Color,
    val onAccent: Color,
    val accentSoft: Color,
    val accentLine: Color,
    val green: Color,
    val greenSoft: Color,
    val red: Color,
    val redSoft: Color,
    val yellow: Color,
    val yellowSoft: Color,
    val cyan: Color,
    val cyanSoft: Color,
    val violet: Color,
    val diffAdd: Color,
    val diffDel: Color,
    val diffAddWord: Color,
    val diffDelWord: Color,
    val focus: Color,
)

val PledGraphitePalette = PledPalette(
    isDark = true,
    bg = Color(0xFF161616),
    bgSide = Color(0xFF121212),
    surface = Color(0xFF1A1A1A),
    surface2 = Color(0xFF1F1F1F),
    raised = Color(0xFF1D1D1D),
    hover = Color(0xFF212121),
    sel = Color(0xFF292929),
    line = Color(0xFF262626),
    lineStrong = Color(0xFF363636),
    fg = Color(0xFFD4D4D4),
    fgStrong = Color(0xFFF0F0F0),
    fgDim = Color(0xFF8F8F8F),
    fgFaint = Color(0xFF6F6F6F),
    accent = Color(0xFFD9D9D9),
    accentText = Color(0xFFE8E8E8),
    onAccent = Color(0xFF141414),
    accentSoft = Color(0x12FFFFFF),
    accentLine = Color(0x33FFFFFF),
    green = Color(0xFF98C379),
    greenSoft = Color(0x1F98C379),
    red = Color(0xFFE46C6C),
    redSoft = Color(0x1FE46C6C),
    yellow = Color(0xFFF0C761),
    yellowSoft = Color(0x1CF0C761),
    cyan = Color(0xFF6BB5D8),
    cyanSoft = Color(0x1F6BB5D8),
    violet = Color(0xFFAB9DF2),
    diffAdd = Color(0xFF14261A),
    diffDel = Color(0xFF2B1619),
    diffAddWord = Color(0xFF22492C),
    diffDelWord = Color(0xFF5A2429),
    focus = Color(0xFF8C8C8C),
)

val PledLightPalette = PledPalette(
    isDark = false,
    bg = Color(0xFFFAFAFA),
    bgSide = Color(0xFFF3F3F3),
    surface = Color(0xFFF4F4F4),
    surface2 = Color(0xFFFFFFFF),
    raised = Color(0xFFFFFFFF),
    hover = Color(0xFFECECEC),
    sel = Color(0xFFE3E3E3),
    line = Color(0xFFE4E4E4),
    lineStrong = Color(0xFFCFCFCF),
    fg = Color(0xFF2B2B2B),
    fgStrong = Color(0xFF111111),
    fgDim = Color(0xFF5F5F5F),
    fgFaint = Color(0xFF8A8A8A),
    accent = Color(0xFF262626),
    accentText = Color(0xFF1F1F1F),
    onAccent = Color(0xFFFAFAFA),
    accentSoft = Color(0x0F000000),
    accentLine = Color(0x38000000),
    green = Color(0xFF3D7F2A),
    greenSoft = Color(0x1A3D7F2A),
    red = Color(0xFFC0392F),
    redSoft = Color(0x17C0392F),
    yellow = Color(0xFF8A6300),
    yellowSoft = Color(0x21C49614),
    cyan = Color(0xFF1F6F95),
    cyanSoft = Color(0x171F6F95),
    violet = Color(0xFF6A52C9),
    diffAdd = Color(0xFFE6F4E3),
    diffDel = Color(0xFFFBE7E6),
    diffAddWord = Color(0xFFC3E6BC),
    diffDelWord = Color(0xFFF5C4C0),
    focus = Color(0xFF707070),
)

/** Pled Harness corner radii (`Radii::default()` scaled crisply for mobile). */
object PledRadii {
    val Xs = 2.dp
    val Sm = 3.dp
    val Md = 4.dp
    val Lg = 6.dp

    val ShapeXs = RoundedCornerShape(Xs)
    val ShapeSm = RoundedCornerShape(Sm)
    val ShapeMd = RoundedCornerShape(Md)
    val ShapeLg = RoundedCornerShape(Lg)
}

/** Pled Harness official brand mark colors (`assets/pled-mark.svg`). */
object PledMarkColors {
    val Moss = Color(0xFF30362C)
    val Leaf = Color(0xFFD6DCAA)
    val Sage = Color(0xFFA7B67F)
    val Wool = Color(0xFFF0DEB9)
}

val LocalPledColors = staticCompositionLocalOf { PledGraphitePalette }
val LocalPledVisualSettings = staticCompositionLocalOf { AppVisualSettings() }

object PledTheme {
    val colors: PledPalette
        @Composable
        @ReadOnlyComposable
        get() = LocalPledColors.current

    val visual: AppVisualSettings
        @Composable
        @ReadOnlyComposable
        get() = LocalPledVisualSettings.current
}

private fun PledPalette.toMaterialColorScheme() = if (isDark) {
    darkColorScheme(
        primary = accent,
        onPrimary = onAccent,
        primaryContainer = sel,
        onPrimaryContainer = fgStrong,
        secondary = fgDim,
        onSecondary = onAccent,
        secondaryContainer = surface2,
        onSecondaryContainer = fgStrong,
        tertiary = green,
        onTertiary = onAccent,
        background = bg,
        onBackground = fg,
        surface = surface,
        onSurface = fgStrong,
        surfaceVariant = surface2,
        onSurfaceVariant = fgDim,
        surfaceContainerLowest = bgSide,
        surfaceContainerLow = bg,
        surfaceContainer = surface,
        surfaceContainerHigh = raised,
        surfaceContainerHighest = surface2,
        outline = line,
        outlineVariant = lineStrong,
        error = red,
        onError = onAccent,
        errorContainer = redSoft,
        onErrorContainer = red,
        scrim = Color(0x99000000),
    )
} else {
    lightColorScheme(
        primary = accent,
        onPrimary = onAccent,
        primaryContainer = sel,
        onPrimaryContainer = fgStrong,
        secondary = fgDim,
        onSecondary = onAccent,
        secondaryContainer = surface2,
        onSecondaryContainer = fgStrong,
        tertiary = green,
        onTertiary = onAccent,
        background = bg,
        onBackground = fg,
        surface = surface,
        onSurface = fgStrong,
        surfaceVariant = surface2,
        onSurfaceVariant = fgDim,
        surfaceContainerLowest = bgSide,
        surfaceContainerLow = bg,
        surfaceContainer = surface,
        surfaceContainerHigh = raised,
        surfaceContainerHighest = surface2,
        outline = line,
        outlineVariant = lineStrong,
        error = red,
        onError = onAccent,
        errorContainer = redSoft,
        onErrorContainer = red,
        scrim = Color(0x47000000),
    )
}

private val PledTypography = Typography(
    headlineSmall = TextStyle(
        fontSize = 20.sp,
        lineHeight = 26.sp,
        fontWeight = FontWeight.SemiBold,
        letterSpacing = (-0.2).sp,
    ),
    titleLarge = TextStyle(
        fontSize = 16.sp,
        lineHeight = 22.sp,
        fontWeight = FontWeight.SemiBold,
        letterSpacing = (-0.1).sp,
    ),
    titleMedium = TextStyle(
        fontSize = 14.sp,
        lineHeight = 20.sp,
        fontWeight = FontWeight.Medium,
    ),
    bodyLarge = TextStyle(
        fontSize = 14.sp,
        lineHeight = 21.sp,
    ),
    bodyMedium = TextStyle(
        fontSize = 14.sp,
        lineHeight = 21.sp,
    ),
    bodySmall = TextStyle(
        fontSize = 12.sp,
        lineHeight = 17.sp,
    ),
    labelLarge = TextStyle(
        fontSize = 13.sp,
        lineHeight = 18.sp,
        fontWeight = FontWeight.Medium,
        fontFeatureSettings = "tnum",
    ),
    labelMedium = TextStyle(
        fontSize = 12.sp,
        lineHeight = 16.sp,
        fontWeight = FontWeight.Medium,
        fontFeatureSettings = "tnum",
    ),
    labelSmall = TextStyle(
        fontSize = 11.sp,
        lineHeight = 14.sp,
        fontWeight = FontWeight.Normal,
        fontFamily = FontFamily.Monospace,
        fontFeatureSettings = "tnum",
    ),
)

private val PledDarkColorScheme = PledGraphitePalette.toMaterialColorScheme()
private val PledLightColorScheme = PledLightPalette.toMaterialColorScheme()

private val PledShapes = Shapes(
    extraSmall = PledRadii.ShapeXs,
    small = PledRadii.ShapeSm,
    medium = PledRadii.ShapeMd,
    large = PledRadii.ShapeLg,
    extraLarge = PledRadii.ShapeLg,
)

@Composable
fun PledTheme(
    visualSettings: AppVisualSettings = AppVisualSettings(),
    content: @Composable () -> Unit,
) {
    val palette = if (visualSettings.isDarkTheme) PledGraphitePalette else PledLightPalette
    val colorScheme = if (visualSettings.isDarkTheme) PledDarkColorScheme else PledLightColorScheme
    val baseDensity = LocalDensity.current
    val scaledDensity = remember(baseDensity, visualSettings.uiScale, visualSettings.fontScale) {
        Density(
            density = baseDensity.density * visualSettings.uiScale,
            fontScale = baseDensity.fontScale * visualSettings.fontScale,
        )
    }
    CompositionLocalProvider(
        LocalPledColors provides palette,
        LocalPledVisualSettings provides visualSettings,
        LocalDensity provides scaledDensity,
    ) {
        MaterialTheme(
            colorScheme = colorScheme,
            typography = PledTypography,
            shapes = PledShapes,
            content = content,
        )
    }
}
