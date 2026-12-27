package dev.sharely.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** The app's line drawings, on a 24 by 24 grid. The iPhone app uses Apple's own. */
object Icons {
    val Image = lines("M6 4h12a3 3 0 0 1 3 3v10a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3z", "M7 9.500a1.500 1.500 0 1 0 3 0a1.500 1.500 0 1 0-3 0", "M4 18l5-5 4 4 3-3 4 4")
    val Video = lines("M6 5h12a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V8a3 3 0 0 1 3-3z", "M10 9l5 3-5 3z")
    val Doc = lines("M6 3h8l4 4v14H6z", "M9 12h6", "M9 16h6")
    val Music = lines("M9 18V5l10-2v13", "M4 18a2.500 2.500 0 1 0 5 0a2.500 2.500 0 1 0-5 0", "M14 16a2.500 2.500 0 1 0 5 0a2.500 2.500 0 1 0-5 0")
    val Note = lines("M4 20l1-4L16 5l3 3L8 19z")
    val Folder = lines("M3 6h6l2 2h10v11H3z")
    val Send = lines("M21 3L3 11l7 3 3 7z", "M21 3L10 14")
    val Receive = lines("M12 4v11", "M7 11l5 5 5-5", "M5 20h14")
    val Upload = lines("M12 15V4", "M7 9l5-5 5 5", "M4 15v5h16v-5")
    val Up = lines("M12 20V6", "M6 12l6-6 6 6")
    val Home = lines("M4 11l8-7 8 7v9H4z")
    val Chat = lines("M4 5h16v11H9l-5 4z")
    val People = lines("M5.500 8a3.500 3.500 0 1 0 7 0a3.500 3.500 0 1 0-7 0", "M3 20c0-4 3-6 6-6s6 2 6 6", "M16 5a3.500 3.500 0 0 1 0 6.500", "M18 14c2 1 3 3 3 6")
    val Me = lines("M8 8a4 4 0 1 0 8 0a4 4 0 1 0-8 0", "M4 21c0-5 4-7 8-7s8 2 8 7")
    val Link = lines("M10 14a4 4 0 0 0 6 0l3-3a4 4 0 0 0-6-6l-1 1", "M14 10a4 4 0 0 0-6 0l-3 3a4 4 0 0 0 6 6l1-1")
    val Phone = lines("M9 2h6a3 3 0 0 1 3 3v14a3 3 0 0 1-3 3H9a3 3 0 0 1-3-3V5a3 3 0 0 1 3-3z", "M11 18h2")
    val Scan = lines("M4 9V4h5", "M15 4h5v5", "M20 15v5h-5", "M9 20H4v-5", "M8 12h8")
    val Light = lines("M13 3L5 14h6l-1 7 8-11h-6z")
    val Search = lines("M5 11a6 6 0 1 0 12 0a6 6 0 1 0-12 0", "M16 16l5 5")
    val Back = lines("M15 5l-7 7 7 7")
    val Next = lines("M9 5l7 7-7 7")
    val Close = lines("M6 6l12 12", "M18 6L6 18")
    val Done = lines("M5 12l5 5 9-10")
    val Bell = lines("M6 17V11a6 6 0 0 1 12 0v6l2 1H4z", "M10 21h4")
    val Pause = lines("M8 5v14", "M16 5v14")
    val Play = lines("M8 5l11 7-11 7z")
    val Add = lines("M12 5v14", "M5 12h14")
    val More = lines("M12 5v.010", "M12 12v.010", "M12 19v.010")
    val Clip = lines("M20 11l-8.500 8.500a5 5 0 0 1-7-7L13 4a3.500 3.500 0 0 1 5 5l-8 8a2 2 0 0 1-3-3l7-7")
    val Smile = lines("M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0", "M8 14c1 2 2.500 3 4 3s3-1 4-3", "M9 9v.010", "M15 9v.010")
    val Settings = lines("M4 7h9", "M17 7h3", "M13 7a2 2 0 1 0 4 0a2 2 0 1 0-4 0", "M4 17h3", "M11 17h9", "M7 17a2 2 0 1 0 4 0a2 2 0 1 0-4 0")

    private fun lines(vararg paths: String): ImageVector {
        val vector = ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
        paths.forEach {
            vector.addPath(
                pathData = PathParser().parsePathString(it).toNodes(),
                stroke = SolidColor(Color.Black),
                strokeLineWidth = 2f,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            )
        }
        return vector.build()
    }
}

/** An icon beside words that say the same, so a screen reader skips it. */
@Composable
fun Drawing(icon: ImageVector, size: Dp = 22.dp, tint: Color = LocalContentColor.current) =
    Icon(icon, contentDescription = null, modifier = Modifier.size(size), tint = tint)

/** A drawing on a coloured patch. */
@Composable
fun Badge(icon: ImageVector, back: Color, shape: Shape, size: Dp = 42.dp, tint: Color = Color.White) {
    Box(Modifier.size(size).clip(shape).background(back), contentAlignment = Alignment.Center) {
        Drawing(icon, size * 0.48f, tint)
    }
}
