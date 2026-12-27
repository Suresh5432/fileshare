package dev.sharely.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** The files on their way: from whom to whom, how far, how fast. */
@Composable
fun SendingScreen(onClose: () -> Unit, onChat: (String) -> Unit) {
    val context = LocalContext.current
    val known by Outgoing.sending.collectAsState()
    val sending = known
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) Outgoing.add(context, uris.map(context::pickedFile))
    }
    StayLit(sending?.running == true)
    Column(Modifier.fillMaxSize()) {
        val title = when {
            sending == null -> "Nothing to send"
            sending.running -> "Sending"
            sending.sent == sending.files.size -> "Sent"
            sending.sent == 0 -> "Not sent"
            else -> "Partly sent"
        }
        TopLine(title, onClose, close = true) {
            if (sending?.running == true) Pill("Stop", strong = false) { Outgoing.stopAll() }
        }
        if (sending == null) return@Column Hint("Choose files on the Home screen.")
        Page(Modifier.weight(1f)) {
            Column(Modifier.fillMaxWidth().card()) {
                Row(
                    Modifier.fillMaxWidth().padding(vertical = 20.dp, horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceEvenly,
                ) {
                    Person(myFace(), "You")
                    Way(done = !sending.running && sending.failed == 0)
                    Person(sending.to.avatar, sending.to.name)
                }
                val queued = sending.files.any { it.note != null && it.stage == Stage.SENT }
                Figures(
                    "Files" to "${sending.sent} of ${sending.files.size}",
                    "Size" to if (sending.done >= sending.total) formatBytes(sending.total.toULong()) else "${formatBytes(sending.done.toULong())} of ${formatBytes(sending.total.toULong())}",
                    "Speed" to when {
                        queued -> "–"
                        !sending.running -> "Done"
                        sending.bytesPerSecond > 0 -> "${formatBytes(sending.bytesPerSecond.toULong())}/s"
                        else -> "…"
                    },
                )
            }
            Heading("Files", if (!sending.running && sending.sent < sending.files.size) "Try again" else null) { Outgoing.retry(context) }
            RowsCard(sending.files) { one ->
                val size = formatBytes(one.file.size.toULong())
                CardRow(
                    one.file.name,
                    when (one.stage) {
                        Stage.WAITING -> "Waiting · $size"
                        Stage.SENDING -> if (one.done > 0) "${formatBytes(one.done.toULong())} of $size" else waiting(sending.to)
                        Stage.SENT -> "${one.note ?: "Sent"} · $size"
                        Stage.FAILED -> one.note ?: "Not sent"
                        Stage.STOPPED -> "Stopped"
                    },
                    isError = one.stage == Stage.FAILED,
                    progress = if (one.stage == Stage.SENDING || one.stage == Stage.WAITING) one.fraction else null,
                    start = { FilePicture(one.file) },
                ) {
                    when (one.stage) {
                        Stage.WAITING, Stage.SENDING -> IconAction(Icons.Close, "Do not send ${one.file.name}", { Outgoing.stop(one.id) })
                        Stage.SENT -> Drawing(Icons.Done, 20.dp, MaterialTheme.colorScheme.primary)
                        else -> Unit
                    }
                }
            }
            sending.unchecked?.let {
                InfoCard {
                    Text("Check who got it", style = MaterialTheme.typography.titleSmall)
                    Text("The other device should show the same code:")
                    Text(it, fontWeight = FontWeight.Bold)
                }
            } ?: Hint("🔒 Only you and ${if (sending.to is Receiver.MyDevices) "your devices" else sending.to.name} can open these files")
        }
        Row(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            BigButton("Add files", Icons.Folder, null, Modifier.weight(1f)) { picker.launch(arrayOf("*/*")) }
            (sending.to as? Receiver.InChat)?.let { to -> BigButton("Chat", Icons.Chat, null, Modifier.weight(1f)) { onChat(to.key) } }
        }
    }
}

private fun waiting(to: Receiver) = when (to) {
    is Receiver.Direct -> "Waiting for them to accept…"
    is Receiver.Nearby -> "Connecting…"
    else -> "Getting ready…"
}

@Composable
private fun Person(avatar: UShort?, name: String) {
    Column(Modifier.width(96.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Face(avatar, name, 68.dp)
        Text(
            name,
            style = MaterialTheme.typography.titleSmall,
            textAlign = TextAlign.Center,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(top = 8.dp),
        )
    }
}

/** The dotted way from one to the other. */
@Composable
private fun Way(done: Boolean) {
    val line = MaterialTheme.colorScheme.primary
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Canvas(Modifier.size(92.dp, 34.dp)) {
            val path = Path().apply {
                moveTo(4f, size.height)
                quadraticTo(size.width / 2, -size.height * 0.7f, size.width - 4f, size.height)
            }
            drawPath(path, line.copy(alpha = 0.6f), style = Stroke(2.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 5.dp.toPx()))))
            drawCircle(line, 3.dp.toPx(), Offset(size.width - 4f, size.height - 2f))
        }
        Drawing(if (done) Icons.Done else Icons.Up, 24.dp, line)
    }
}
