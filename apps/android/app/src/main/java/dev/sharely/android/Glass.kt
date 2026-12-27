package dev.sharely.android

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.res.imageResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt

// The website's colours (apps/web-link/src/styles/tokens.css).
private val LightColors = lightColorScheme(
    primary = Color(0xFF2C46D4),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFD5DDFF),
    onPrimaryContainer = Color(0xFF0D1233),
    secondaryContainer = Color(0xFFD5DDFF),
    onSecondaryContainer = Color(0xFF0D1233),
    background = Color(0xFFE9EDFF),
    onBackground = Color(0xFF0D1233),
    surface = Color(0xFFF3F5FF),
    onSurface = Color(0xFF0D1233),
    surfaceVariant = Color(0xFFD9E0FB),
    onSurfaceVariant = Color(0xFF3F4873),
    surfaceContainer = Color(0xFFFAFBFF),
    surfaceContainerHigh = Color(0xFFFAFBFF),
    surfaceContainerHighest = Color(0xFFDDE3FA),
    outline = Color(0xFF6A74A3),
    outlineVariant = Color(0xFFB9C2E6),
    error = Color(0xFFB3243E),
    onError = Color.White,
)

private val DarkColors = darkColorScheme(
    primary = Color(0xFFB9C6FF),
    onPrimary = Color(0xFF10163F),
    primaryContainer = Color(0xFF2C3A92),
    onPrimaryContainer = Color(0xFFF1F3FF),
    secondaryContainer = Color(0xFF2C3A92),
    onSecondaryContainer = Color(0xFFF1F3FF),
    background = Color(0xFF0A0E2A),
    onBackground = Color(0xFFF1F3FF),
    surface = Color(0xFF10153A),
    onSurface = Color(0xFFF1F3FF),
    surfaceVariant = Color(0xFF2A3268),
    onSurfaceVariant = Color(0xFFCCD4F8),
    surfaceContainer = Color(0xFF181E48),
    surfaceContainerHigh = Color(0xFF181E48),
    surfaceContainerHighest = Color(0xFF2A3268),
    outline = Color(0xFF8E99CF),
    outlineVariant = Color(0xFF3B457F),
    error = Color(0xFFFF9A9A),
    onError = Color(0xFF3A0610),
)

private val GlassShapes = Shapes(
    extraSmall = RoundedCornerShape(14.dp),
    small = RoundedCornerShape(16.dp),
    medium = RoundedCornerShape(24.dp),
    large = RoundedCornerShape(28.dp),
    extraLarge = RoundedCornerShape(32.dp),
)

/** The blue of a button that does a screen's main work, the same by day and night. */
val ButtonBlue = Color(0xFF3F57EF)

/** What lies behind every pane: the ribbon as frosted glass would show it, and where. */
private class Backdrop(val frosted: ImageBitmap, val dark: Boolean) {
    var size by mutableStateOf(IntSize.Zero)
}

private val LocalBackdrop = staticCompositionLocalOf<Backdrop?> { null }

/** Sharely's colours and shapes, light or dark with the system, over the ribbon. */
@Composable
fun SharelyTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val frosted = ImageBitmap.imageResource(R.drawable.ribbon_frosted)
    val backdrop = remember(frosted, dark) { Backdrop(frosted, dark) }
    MaterialTheme(colorScheme = if (dark) DarkColors else LightColors, shapes = GlassShapes) {
        CompositionLocalProvider(
            LocalBackdrop provides backdrop,
            LocalContentColor provides MaterialTheme.colorScheme.onBackground,
        ) {
            Box(
                Modifier
                    .fillMaxSize()
                    .background(MaterialTheme.colorScheme.background)
                    .onSizeChanged { backdrop.size = it },
            ) {
                Image(
                    painter = painterResource(R.drawable.ribbon),
                    contentDescription = null,
                    contentScale = ContentScale.FillBounds,
                    alpha = RIBBON,
                    modifier = Modifier.matchParentSize(),
                )
                content()
            }
        }
    }
}

/**
 * A pane of frosted glass. Android blurs only what is above a view, not what is behind it,
 * but behind a pane there is only ever the ribbon. So the pane draws its own part of a
 * ribbon that was blurred beforehand, which works on every version and costs next to nothing.
 */
@Composable
fun Modifier.glass(shape: Shape): Modifier {
    val backdrop = LocalBackdrop.current
    val dark = backdrop?.dark ?: isSystemInDarkTheme()
    val paper = MaterialTheme.colorScheme.background
    var position by remember { mutableStateOf(Offset.Zero) }
    val edge = remember(dark) {
        val light = if (dark) Color(0xFFDCE4FF) else Color.White
        val (bright, faint) = if (dark) 0.5f to 0.1f else 0.95f to 0.35f
        Brush.linearGradient(
            0f to light.copy(alpha = bright),
            0.4f to light.copy(alpha = faint),
            0.65f to light.copy(alpha = faint),
            1f to light.copy(alpha = bright),
        )
    }
    val pane = if (dark) Color(0xFFA0B2FF).copy(alpha = 0.13f) else Color.White.copy(alpha = 0.6f)
    return this
        .onGloballyPositioned { position = it.positionInRoot() }
        .clip(shape)
        .drawBehind {
            drawRect(paper)
            if (backdrop != null && backdrop.size != IntSize.Zero) {
                drawImage(
                    image = backdrop.frosted,
                    dstOffset = IntOffset(-position.x.roundToInt(), -position.y.roundToInt()),
                    dstSize = backdrop.size,
                    alpha = if (dark) RIBBON * 0.55f else RIBBON,
                )
            }
            drawRect(pane)
        }
        .border(1.dp, edge, shape)
}

private const val RIBBON = 0.5f
