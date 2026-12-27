package dev.sharely.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/** The files on their way: from whom to whom, how far, how fast. More people can be asked in. */
@Composable
fun SendingScreen(onClose: () -> Unit, onChat: (String) -> Unit, onInvite: () -> Unit, onAll: () -> Unit) {
    val context = LocalContext.current
    val known by Outgoing.sending.collectAsState()
    val sending = known
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) Outgoing.add(context, uris.map(context::pickedFile))
    }
    StayLit(sending?.running == true)
    Column(Modifier.fillMaxSize()) {
        TopLine(sending?.let(::titleOf) ?: "Nothing to send", onClose, close = true) {
            if (sending?.running == true) Pill("Stop", strong = false) { Outgoing.stopAll() }
            if (sending != null) Box(Modifier.padding(start = 8.dp)) { Pill("Invite", Icons.Add, onClick = onInvite) }
        }
        if (sending == null) return@Column Hint("Choose files on the Home screen.")
        val people = sending.people
        Page(Modifier.weight(1f)) {
            val allSent = sending.sent == sending.files.size
            val (sent, total) = formatBytes(sending.done.toULong()) to formatBytes(sending.total.toULong())
            ConnectedCard(
                from = listOf(Party("You", myFace())),
                to = people.map { Party(it.name, it.avatar) },
                moving = sending.running && !sending.paused,
                icon = if (!sending.running && allSent) Icons.Done else Icons.Upload,
                status = when {
                    !sending.running && allSent -> if (sending.files.size == 1) "File sent" else "Files sent"
                    !sending.running -> "${sending.files.size - sending.sent} not sent"
                    sending.paused -> "Paused"
                    people.size > 1 -> "Sending to ${sending.to.name}"
                    else -> "Sending files"
                },
                items = "${sending.sent} of ${sending.files.size}",
                size = if (sending.done >= sending.total) total else "$sent / $total",
                speed = when {
                    sending.files.any { it.note != null && it.stage == Stage.SENT } -> "–"
                    !sending.running -> if (allSent) "Done" else "–"
                    sending.paused -> "–"
                    sending.bytesPerSecond > 0 -> "${formatBytes(sending.bytesPerSecond.toULong())}/s"
                    else -> "…"
                },
            ) {
                if (!sending.running && !allSent) Box(Modifier.padding(bottom = 16.dp)) { Pill("Try again") { Outgoing.retry(context) } }
            }
            Heading("Details", "View all", onAll)
            people.forEach { to ->
                val files = sending.files.filter { it.to.id == to.id }
                Column(Modifier.fillMaxWidth().card()) {
                    PartyLine(Party(to.name, to.avatar), files.first().at, "To ${to.name}")
                    files.forEach { one ->
                        HorizontalDivider(Modifier.padding(horizontal = 14.dp), color = MaterialTheme.colorScheme.outlineVariant)
                        SentRow(one, sending.paused)
                    }
                }
            }
            // Nobody can vouch for a device that is not known.
            if (people.none { it.isStranger }) {
                Hint("🔒 Only you and ${if (people.size > 1) "the people you chose" else if (sending.to is Receiver.MyDevices) "your devices" else sending.to.name} can open these files")
            }
        }
        Row(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            BigButton("Add files", Icons.Folder, null, Modifier.weight(1f)) { picker.launch(arrayOf("*/*")) }
            (people.singleOrNull() as? Receiver.InChat)?.let { to -> BigButton("Chat", Icons.Chat, null, Modifier.weight(1f)) { onChat(to.key) } }
        }
    }
}

private fun titleOf(sending: Sending): String {
    val to = sending.to
    return when {
        sending.running && to !is Receiver.Nearby && to !is Receiver.Direct && to !is Receiver.InRoom -> "Sending"
        sending.running -> if (sending.files.any { it.to.id == to.id && (it.done > 0 || it.stage == Stage.SENT) }) "Connected" else "Connecting…"
        sending.sent == sending.files.size -> "Sent"
        sending.sent == 0 -> "Not sent"
        else -> "Partly sent"
    }
}

@Composable
private fun SentRow(one: OutgoingFile, paused: Boolean) {
    val size = formatBytes(one.file.size.toULong())
    val moving = one.stage == Stage.SENDING && one.done > 0
    FileRow(
        one.file.name,
        strong = if (moving) formatBytes(one.done.toULong()) else null,
        detail = when (one.stage) {
            Stage.WAITING -> "Waiting · $size"
            Stage.SENDING -> if (moving) " / $size" + if (paused) " · Paused" else "" else waiting(one.to)
            Stage.SENT -> "${one.note ?: "Sent"} · $size"
            Stage.FAILED -> one.note ?: "Not sent"
            Stage.STOPPED -> "Stopped"
        },
        isError = one.stage == Stage.FAILED,
        progress = if (one.stage == Stage.SENDING || one.stage == Stage.WAITING) one.fraction else null,
        picture = { FilePicture(one.file, 60.dp) },
    ) {
        when (one.stage) {
            Stage.WAITING, Stage.SENDING -> {
                // What the phone uploads in the background goes by itself.
                if (moving) IconAction(if (paused) Icons.Play else Icons.Pause, if (paused) "Go on with ${one.file.name}" else "Pause ${one.file.name}", { Outgoing.pause(!paused) })
                IconAction(Icons.Close, "Do not send ${one.file.name}", { Outgoing.stop(one.id) })
            }
            Stage.SENT -> Box(Modifier.padding(end = 10.dp)) { Drawing(Icons.Done, 20.dp, MaterialTheme.colorScheme.primary) }
            else -> Unit
        }
    }
}

private fun waiting(to: Receiver) = when (to) {
    is Receiver.Direct -> "Waiting for them to accept…"
    is Receiver.Nearby -> "Connecting…"
    is Receiver.InRoom -> if (to.known) "Connecting…" else "Waiting for them to accept…"
    else -> "Getting ready…"
}
