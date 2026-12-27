package dev.sharely.android

import android.text.format.DateFormat
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import java.util.Date

/** Someone at one end of a transfer. */
data class Party(val name: String, val avatar: UShort?)

/** Two ends and the files flying between them, with what is known of the transfer below. */
@Composable
fun ConnectedCard(
    from: List<Party>,
    to: List<Party>,
    /** Files are flying now. */
    moving: Boolean,
    icon: ImageVector,
    status: String,
    items: String,
    size: String,
    speed: String,
    extra: @Composable ColumnScope.() -> Unit = {},
) {
    Column(Modifier.fillMaxWidth().card(), horizontalAlignment = Alignment.CenterHorizontally) {
        Row(
            Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, top = 22.dp),
            verticalAlignment = Alignment.Top,
        ) {
            Side(from)
            Way(moving, Modifier.weight(1f).height(72.dp).padding(horizontal = 4.dp))
            Side(to)
        }
        Drawing(icon, 28.dp, MaterialTheme.colorScheme.primary)
        Text(
            status,
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.Bold,
            textAlign = TextAlign.Center,
            modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 6.dp, bottom = 16.dp),
        )
        extra()
        Figures("Items" to items, "Size" to size, "Speed" to speed, wide = 1)
    }
}

/** One face, or the first few of many. */
@Composable
private fun Side(people: List<Party>) {
    Column(Modifier.width(104.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        val some = people.take(3)
        val size = if (some.size == 1) 68.dp else 48.dp
        Row(
            Modifier.height(72.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(if (some.size == 1) 0.dp else (-20).dp),
        ) {
            some.forEach { one ->
                Box(Modifier.background(MaterialTheme.colorScheme.surface, CircleShape).padding(2.dp)) { Face(one.avatar, one.name, size) }
            }
        }
        Text(
            people.singleOrNull()?.name ?: "${people.size} people",
            style = MaterialTheme.typography.titleSmall,
            textAlign = TextAlign.Center,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(top = 6.dp),
        )
    }
}

/** "Ann", "Ann and Ben", "Ann and 3 others". */
fun namesOf(names: List<String>): String = when (names.size) {
    0 -> ""
    1 -> names[0]
    2 -> "${names[0]} and ${names[1]}"
    else -> "${names[0]} and ${names.size - 1} others"
}

private val Tiles = listOf(Kind.IMAGES.color, Kind.VIDEOS.color, Kind.DOCS.color)

/** The dashed way from one to the other, with files on it while they fly. */
@Composable
private fun Way(moving: Boolean, modifier: Modifier) {
    val line = MaterialTheme.colorScheme.primary
    if (!moving) return Canvas(modifier) { way(line) }
    val flight by rememberInfiniteTransition(label = "files").animateFloat(
        initialValue = 0f, targetValue = 1f, label = "flight",
        animationSpec = infiniteRepeatable(tween(2_600, easing = LinearEasing)),
    )
    Canvas(modifier) {
        way(line)
        Tiles.forEachIndexed { at, color -> tile((flight + at / 3f) % 1f, color) }
    }
}

private fun DrawScope.way(line: Color) {
    val path = Path().apply {
        moveTo(0f, size.height * 0.55f)
        quadraticTo(size.width / 2, -size.height * 0.25f, size.width, size.height * 0.55f)
    }
    val dashes = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 5.dp.toPx()))
    drawPath(path, line.copy(alpha = 0.55f), style = Stroke(1.5.dp.toPx(), cap = StrokeCap.Round, pathEffect = dashes))
}

/** A small file at [part] of the way, faint near both ends. */
private fun DrawScope.tile(part: Float, color: Color) {
    val rest = 1 - part
    val x = part * size.width
    val y = (rest * rest + part * part) * size.height * 0.55f - 2 * rest * part * size.height * 0.25f
    val seen = (minOf(part, rest) * 6).coerceIn(0f, 1f)
    val (wide, high) = 14.dp.toPx() to 17.dp.toPx()
    val corner = Offset(x - wide / 2, y - high / 2)
    drawRoundRect(color.copy(alpha = seen), corner, Size(wide, high), CornerRadius(4.dp.toPx()))
    for (row in 1..2) {
        val at = corner.y + high * row / 3
        drawLine(Color.White.copy(alpha = seen), Offset(corner.x + wide * 0.25f, at), Offset(corner.x + wide * 0.75f, at), 1.5.dp.toPx(), StrokeCap.Round)
    }
}

/** Whose files follow, and since when; it stands at the right. */
@Composable
fun PartyLine(party: Party, atMillis: Long, title: String = party.name) {
    val context = LocalContext.current
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End),
    ) {
        Column(Modifier.weight(1f, fill = false), horizontalAlignment = Alignment.End) {
            Text(title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                "${dayName(atMillis / 1000)} ${DateFormat.getTimeFormat(context).format(Date(atMillis))}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Face(party.avatar, party.name, 38.dp)
    }
}

/** A file with its picture and how far it is: [strong] is the part of the words in blue. */
@Composable
fun FileRow(
    name: String,
    strong: String?,
    detail: String,
    isError: Boolean = false,
    progress: Float? = null,
    picture: @Composable () -> Unit,
    end: @Composable RowScope.() -> Unit = {},
) {
    Row(
        Modifier.fillMaxWidth().padding(start = 14.dp, end = 6.dp, top = 10.dp, bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        picture()
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(name, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            progress?.let {
                LinearProgressIndicator(
                    progress = { it },
                    modifier = Modifier.fillMaxWidth(),
                    color = ButtonBlue,
                    trackColor = MaterialTheme.colorScheme.surfaceVariant,
                    drawStopIndicator = {},
                )
            }
            Text(
                buildAnnotatedString {
                    strong?.let { withStyle(SpanStyle(MaterialTheme.colorScheme.primary, fontWeight = FontWeight.Bold)) { append(it) } }
                    append(detail)
                },
                style = MaterialTheme.typography.bodySmall,
                color = if (isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = if (isError) 4 else 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        end()
    }
}
