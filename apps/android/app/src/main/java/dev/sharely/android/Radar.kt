package dev.sharely.android

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin
import uniffi.sharely_ffi.PeerInfo

/** Who is nearby, around this phone. */
@Composable
fun Radar(peers: List<PeerInfo>, selected: String?, looking: Boolean, onPick: (PeerInfo, String) -> Unit) {
    val line = MaterialTheme.colorScheme.outline
    val beam = MaterialTheme.colorScheme.primary
    val chats by Chats.list.collectAsState()
    BoxWithConstraints(Modifier.fillMaxWidth().aspectRatio(1f), contentAlignment = Alignment.Center) {
        val side = maxWidth
        Canvas(Modifier.fillMaxSize()) {
            for (part in listOf(0.48f, 0.33f, 0.18f)) {
                drawCircle(line.copy(alpha = 0.45f), radius = size.width * part, style = Stroke(1.dp.toPx()))
            }
        }
        if (looking) {
            val turn by rememberInfiniteTransition(label = "radar").animateFloat(
                initialValue = 0f,
                targetValue = 360f,
                animationSpec = infiniteRepeatable(tween(3_000, easing = LinearEasing), RepeatMode.Restart),
                label = "radar",
            )
            Canvas(Modifier.fillMaxSize().rotate(turn)) {
                drawCircle(
                    Brush.sweepGradient(0f to Color.Transparent, 0.75f to Color.Transparent, 1f to beam.copy(alpha = 0.35f)),
                    radius = size.width * 0.48f,
                )
            }
        }
        Face(null, "Me", 48.dp)
        peers.forEachIndexed { at, peer ->
            val turn = -PI / 2 + 2 * PI * at / peers.size + 0.5
            val far = if (peers.size > 5 && at % 2 == 1) 0.24f else 0.36f
            val name = peer.name ?: "Unknown device"
            // A friend's contact has the friend's name.
            val avatar = chats?.people?.people?.firstOrNull { it.name == peer.name }?.avatar
            Column(
                Modifier
                    .offset(side * (far * cos(turn).toFloat()), side * (far * sin(turn).toFloat()))
                    .width(96.dp)
                    .clickable(onClickLabel = "Send to $name") { onPick(peer, name) },
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Face(avatar, name, if (peer.address == selected) 54.dp else 44.dp)
                Text(name, style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
            }
        }
    }
}
