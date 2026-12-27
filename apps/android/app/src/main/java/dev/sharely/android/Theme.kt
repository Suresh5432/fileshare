package dev.sharely.android

import android.app.Activity
import android.content.Context
import androidx.compose.foundation.background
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
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.unit.dp

// Sharely's blue, as on the website, on plain light or dark paper.
private val LightColors = lightColorScheme(
    primary = Color(0xFF2C46D4),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFD5DDFF),
    onPrimaryContainer = Color(0xFF0D1233),
    secondaryContainer = Color(0xFFD5DDFF),
    onSecondaryContainer = Color(0xFF0D1233),
    background = Color(0xFFF4F6FF),
    onBackground = Color(0xFF0D1233),
    surface = Color.White,
    onSurface = Color(0xFF0D1233),
    surfaceVariant = Color(0xFFE6EBFF),
    onSurfaceVariant = Color(0xFF56608C),
    surfaceContainer = Color.White,
    surfaceContainerHigh = Color.White,
    surfaceContainerHighest = Color(0xFFDDE3FA),
    outline = Color(0xFF6A74A3),
    outlineVariant = Color(0xFFDFE5FA),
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

private val CardShapes = Shapes(
    extraSmall = RoundedCornerShape(14.dp),
    small = RoundedCornerShape(16.dp),
    medium = RoundedCornerShape(22.dp),
    large = RoundedCornerShape(28.dp),
    extraLarge = RoundedCornerShape(32.dp),
)

/** The blue of a button that does a screen's main work, the same by day and night. */
val ButtonBlue = Color(0xFF3F57EF)

/** The two big buttons, the same by day and night. White text on every part of them reads well. */
val SendBlue = Brush.linearGradient(listOf(Color(0xFF4F68FA), Color(0xFF3347DD)))
val ReceiveGreen = Brush.linearGradient(listOf(Color(0xFF15854A), Color(0xFF0B6B38)))

/** Light, dark, or as the phone is: what the user chose in the settings. */
object Look {
    private const val KEY = "look"
    val names = listOf("As the phone", "Light", "Dark")

    /** The place in [names]; null until it is read. */
    private var chosen by mutableStateOf<Int?>(null)

    private fun preferences(context: Context) = context.getSharedPreferences("sharely", Context.MODE_PRIVATE)

    fun of(context: Context): Int = chosen ?: preferences(context).getInt(KEY, 0)

    fun choose(context: Context, at: Int) {
        chosen = at
        preferences(context).edit().putInt(KEY, at).apply()
    }

    @Composable
    fun isDark(): Boolean = when (of(LocalContext.current)) {
        1 -> false
        2 -> true
        else -> isSystemInDarkTheme()
    }
}

/** Sharely's colours and shapes, light or dark as chosen. */
@Composable
fun SharelyTheme(content: @Composable () -> Unit) {
    val dark = Look.isDark()
    val view = LocalView.current
    // The clock and battery at the top have to stand out from the page.
    SideEffect {
        val window = (view.context as? Activity)?.window ?: return@SideEffect
        WindowCompat.getInsetsController(window, view).apply {
            isAppearanceLightStatusBars = !dark
            isAppearanceLightNavigationBars = !dark
        }
    }
    MaterialTheme(colorScheme = if (dark) DarkColors else LightColors, shapes = CardShapes) {
        CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground) {
            Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) { content() }
        }
    }
}

/** A sheet of paper lying on the page. */
@Composable
fun Modifier.card(shape: Shape = MaterialTheme.shapes.medium): Modifier = this
    .shadow(6.dp, shape, ambientColor = Color(0x334056B8), spotColor = Color(0x334056B8))
    .clip(shape)
    .background(MaterialTheme.colorScheme.surface)

/** Soft patches behind a drawing, with the ink that reads on them. */
object Tint {
    val blue = Color(0xFFE4E9FF)
    val blueInk = Color(0xFF3347DD)
    val green = Color(0xFFDFF5E8)
    val greenInk = Color(0xFF0B6B38)
    val violet = Color(0xFFECE9FF)
    val violetInk = Color(0xFF5B48DB)
    val red = Color(0xFFFDE6E4)
    val redInk = Color(0xFFB8322A)
    val amber = Color(0xFFFFF0D6)
    val amberInk = Color(0xFF8F5600)
    val grey = Color(0xFFE8EBF5)
    val greyInk = Color(0xFF3F4873)
}
