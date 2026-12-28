package dev.sharely.android

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import java.io.File
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.sharely_ffi.NearbyCode
import uniffi.sharely_ffi.NearbyFile
import uniffi.sharely_ffi.NearbyFileStatus
import uniffi.sharely_ffi.NearbyLink
import uniffi.sharely_ffi.NearbyState
import uniffi.sharely_ffi.readNearbyCode

/** "ABC 234 WXYZ", easier to read out. */
fun spaced(code: String) = listOf(code.take(3), code.drop(3).take(3), code.drop(6)).filter { it.isNotEmpty() }.joinToString(" ")

/** Phones and browsers that send to each other without asking each time. */
@Composable
fun ConnectionScreen(sharely: Sharely, onBack: () -> Unit, onScan: () -> Unit) {
    val context = LocalContext.current
    val now by Rooms.state.collectAsState()
    val here = remember { Any() }
    DisposableEffect(here) {
        Rooms.enter(context, here, receiving = false)
        onDispose { Rooms.leave(here) }
    }
    val state = now
    val people = state?.peers.orEmpty().filter { it.link == NearbyLink.CONNECTED }
    Column(Modifier.fillMaxSize()) {
        TopLine(if (people.isEmpty()) "Connect" else "Connected", onBack) { if (people.isEmpty()) Pill("Scan", Icons.Scan, onClick = onScan) }
        when {
            sharely.serverUrl == null -> Hint("Choose a server under Me, Account and settings first.")
            state == null -> Hint("…")
            people.isEmpty() -> Page { Looking(state) }
            else -> Together(state)
        }
    }
}

@Composable
private fun Looking(state: NearbyState) {
    val action = rememberActionState()
    val scope = rememberCoroutineScope()
    var typed by rememberSaveable { mutableStateOf("") }
    Column(Modifier.fillMaxWidth().card().padding(8.dp)) {
        Radar(
            state.peers.map { OnRadar(it.name, it.avatar) { scope.perform(action, "Asking ${it.name}…") { io { Rooms.connect(it.id) }; null } } },
            looking = true,
        )
    }
    Hint(
        if (state.peers.isEmpty()) "Open Sharely on the other phone, or sharely.shop on a computer, on the same Wi-Fi."
        else "Tap a picture to connect. Then files go both ways, without asking each time.",
    )
    val asked = state.peers.filter { it.link == NearbyLink.ASKED }
    if (asked.isNotEmpty()) {
        RowsCard(asked) { peer ->
            CardRow(peer.name, "Waiting for them to accept", start = { Face(peer.avatar, peer.name, 44.dp) }) {
                Pill("Take back", strong = false) { Rooms.disconnect(peer.id) }
            }
        }
    }
    InfoCard {
        Text("Join with an ID", style = MaterialTheme.typography.titleSmall)
        Text("Anyone in a connection can show you its ID or QR code, also from another network.", style = MaterialTheme.typography.bodySmall)
        OutlinedTextField(
            typed, { typed = it }, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text("Connection ID") },
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters, autoCorrectEnabled = false),
        )
        val id = (readNearbyCode(typed) as? NearbyCode.Connection)?.id
        Pill(if (state.joining) "Looking for it…" else "Join", enabled = id != null && !state.joining) {
            scope.perform(action, "Joining…") { io { Rooms.join(id!!) }; null }
        }
        StatusLine(action)
    }
}

@Composable
private fun Together(state: NearbyState) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val action = rememberActionState()
    val notSaved by Rooms.notSaved.collectAsState()
    var inviting by rememberSaveable { mutableStateOf(false) }
    val people = state.peers.filter { it.link == NearbyLink.CONNECTED }
    val files = state.files.filter { it.inConnection }
    val moving = files.filter { it.status == NearbyFileStatus.MOVING || it.status == NearbyFileStatus.WAITING }
    val done = files.filter { it.status == NearbyFileStatus.DONE }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) scope.perform(action, "Getting the files ready…") {
            io { Rooms.share(context, uris.map(context::pickedFile)) }
            null
        }
    }
    StayLit(true)
    Column(Modifier.fillMaxSize()) {
        Page(Modifier.weight(1f)) {
            val speed = moving.sumOf { it.bytesPerSecond.toLong() }
            val held = moving.isNotEmpty() && moving.all { it.paused }
            ConnectedCard(
                from = listOf(Party("You", myFace())),
                to = people.map { Party(it.name, it.avatar) },
                moving = moving.isNotEmpty() && !held,
                icon = if (held) Icons.Pause else if (moving.isEmpty()) Icons.Done else Icons.Upload,
                status = if (moving.isEmpty()) "Connected to ${namesOf(people.map { it.name })}" else if (held) "Paused" else "Files are on their way",
                items = "${done.size} of ${files.size}",
                size = formatBytes(files.sumOf { it.sizeBytes }),
                speed = if (moving.isEmpty() || held) "–" else if (speed > 0) "${formatBytes(speed.toULong())}/s" else "…",
            )
            StatusLine(action)
            state.connection?.let { id ->
                InfoCard {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("Connection ID", style = MaterialTheme.typography.bodySmall)
                            Text(spaced(id), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                        }
                        Pill(if (inviting) "Hide" else "Invite", Icons.Add.takeIf { !inviting }) { inviting = !inviting }
                    }
                    if (inviting) {
                        state.connectionUrl?.let { QrImage(it) }
                        Text("Others scan this, or type the ID under Connect. Everyone here sends to everyone.", style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
            Heading("In this connection")
            RowsCard(people) { peer ->
                CardRow(peer.name, peer.device, start = { Face(peer.avatar, peer.name, 44.dp) }) {
                    IconAction(Icons.Close, "End the connection with ${peer.name}", { Rooms.disconnect(peer.id) })
                }
            }
            Heading("Files")
            if (files.isEmpty()) Hint("Nothing yet. Whatever anyone adds goes to everyone, and is saved by itself.")
            else Column(Modifier.fillMaxWidth().card()) {
                files.forEachIndexed { at, one ->
                    if (at > 0) HorizontalDivider(Modifier.padding(horizontal = 14.dp), color = MaterialTheme.colorScheme.outlineVariant)
                    RoomFileRow(one, one.id !in notSaved)
                }
            }
        }
        Row(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            BigButton("Leave", Icons.Close, null, Modifier.weight(1f)) { Rooms.part() }
            BigButton("Add files", Icons.Send, SendBlue, Modifier.weight(1f)) { picker.launch(arrayOf("*/*")) }
        }
    }
}

/** One file that goes, or came, through the server's rooms. */
@Composable
fun RoomFileRow(one: NearbyFile, saved: Boolean) {
    val context = LocalContext.current
    val size = formatBytes(one.sizeBytes)
    val moving = one.status == NearbyFileStatus.MOVING
    val way = if (one.sent) "To ${one.who}" else "From ${one.who}"
    FileRow(
        one.fileName,
        strong = if (moving) formatBytes(one.doneBytes) else null,
        detail = when (one.status) {
            NearbyFileStatus.WAITING -> "$way · waiting"
            NearbyFileStatus.MOVING -> " / $size · " + if (one.paused) "Paused" else way
            NearbyFileStatus.DONE -> if (saved) "$way · $size" else "$way · Could not be put in Downloads. It is kept in the app."
            NearbyFileStatus.FAILED -> one.error ?: "Failed"
            NearbyFileStatus.CANCELLED -> "$way · stopped"
        },
        isError = one.status == NearbyFileStatus.FAILED || !saved,
        progress = if (moving) (one.doneBytes.toFloat() / one.sizeBytes.toFloat()).coerceIn(0f, 1f) else null,
        picture = {
            val file = File(one.path)
            if (one.status == NearbyFileStatus.DONE && !one.sent) FilePicture(PickedFile(Uri.fromFile(file), one.fileName, file.length(), mediaTypeOf(one.fileName)), 60.dp)
            else KindBadge(Kind.of(mediaTypeOf(one.fileName)), 60.dp)
        },
    ) {
        when (one.status) {
            NearbyFileStatus.WAITING, NearbyFileStatus.MOVING -> {
                if (moving) IconAction(if (one.paused) Icons.Play else Icons.Pause, if (one.paused) "Go on with ${one.fileName}" else "Pause ${one.fileName}", { Rooms.pause(one.id, !one.paused) })
                IconAction(Icons.Close, "Stop ${one.fileName}", { Rooms.cancel(one.id) })
            }
            NearbyFileStatus.DONE -> Box(Modifier.padding(end = 8.dp)) {
                if (one.sent) Drawing(Icons.Done, 20.dp, MaterialTheme.colorScheme.primary)
                else Pill("Open", strong = false) { context.openReceived(File(one.path), one.fileName) }
            }
            else -> if (one.sent && one.inConnection) Pill("Try again", strong = false) { runCatching { Rooms.again(one.id) }.onFailure { context.toast(it.userMessage()) } }
        }
    }
}

/** Files that someone unknown offers through the server, and people who want to connect. */
@Composable
fun RoomQuestions(onConnected: () -> Unit) {
    val now by Rooms.state.collectAsState()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    now?.peers.orEmpty().filter { it.link == NearbyLink.ASKS }.forEach { peer ->
        InfoCard {
            Text("${peer.name} wants to connect", style = MaterialTheme.typography.titleMedium)
            Text("Then files go both ways without asking each time, until one of you leaves.", style = MaterialTheme.typography.bodySmall)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Pill("Connect") {
                    scope.launch {
                        runCatching { io { Rooms.connect(peer.id) } }.onFailure { context.toast(it.userMessage()) }.onSuccess {
                            withTimeoutOrNull(10_000) { Rooms.state.first { it?.connection != null } }?.let { onConnected() }
                        }
                    }
                }
                Pill("Decline", strong = false) { Rooms.disconnect(peer.id) }
            }
        }
    }
    now?.offers.orEmpty().forEach { offer ->
        val known = now?.peers.orEmpty().firstOrNull { it.id == offer.peerId }?.username != null
        InfoCard {
            Text("${offer.from} wants to send you a file", style = MaterialTheme.typography.titleMedium)
            Text("${offer.fileName} · ${formatBytes(offer.sizeBytes)}")
            Text(
                if (known) "They are signed in under this name, and not one of your friends."
                else "You do not know this device, and nothing proves the name it gives.",
                style = MaterialTheme.typography.bodySmall,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Pill("Accept") { Rooms.accept(offer.id) }
                Pill("Decline", strong = false) { Rooms.decline(offer.id) }
            }
        }
    }
}

/** This phone's code, for a sender on another network or with another kind of device. */
@Composable
fun ReceiveCode() {
    val now by Rooms.state.collectAsState()
    val code = now?.code ?: return
    var open by rememberSaveable { mutableStateOf(false) }
    InfoCard {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("Your code", style = MaterialTheme.typography.bodySmall)
                Text(spaced(code), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
            }
            Pill(if (open) "Hide QR" else "Show QR", Icons.Scan, strong = false) { open = !open }
        }
        if (open) now?.codeUrl?.let { QrImage(it) }
        Text("Someone on another network can scan or type it to send to you.", style = MaterialTheme.typography.bodySmall)
    }
}

/** Where a sender types that code. */
@Composable
fun SeekCode() {
    val wanted by Rooms.wanted.collectAsState()
    var typed by rememberSaveable { mutableStateOf("") }
    val code = (readNearbyCode(typed) as? NearbyCode.Room)?.code
    InfoCard {
        Text("On another network?", style = MaterialTheme.typography.titleSmall)
        if (wanted != null) {
            Text("Looking for ${spaced(wanted!!)}. Their picture appears above.")
            Pill("Stop looking", strong = false) {
                typed = ""
                Rooms.seek(null)
            }
        } else {
            OutlinedTextField(
                typed, { typed = it }, Modifier.fillMaxWidth(), singleLine = true,
                label = { Text("The code on their Receive screen") },
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters, autoCorrectEnabled = false),
            )
            Pill("Find them", enabled = code != null) { Rooms.seek(code) }
        }
    }
}
