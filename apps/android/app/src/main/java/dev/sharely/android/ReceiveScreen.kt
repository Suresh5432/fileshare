package dev.sharely.android

import uniffi.sharely_ffi.MetPerson
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import android.Manifest
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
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
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlinx.coroutines.delay
import uniffi.sharely_ffi.ChatList

private const val RETRY_MILLIS = 5_000L

/** While this screen is open, the phone is there for nearby devices to send to. */
@Composable
fun ReceiveScreen(sharely: Sharely, openedAt: Long, onClose: () -> Unit, onConnected: () -> Unit, onAll: () -> Unit, onPassOn: (List<PickedFile>) -> Unit) {
    val context = LocalContext.current
    val vm: ReceiveViewModel = viewModel(factory = ReceiveViewModel.factory(context, sharely))
    val state = vm.state
    val waiting by TransferService.isWaiting.collectAsState()
    val requests by IncomingFiles.requests.collectAsState()
    val chats by Chats.list.collectAsState()
    val incoming by TransferService.arrivingFile.collectAsState()
    val held by TransferService.isPaused.collectAsState()
    // The list outlives the screen; only what came since it was opened is news.
    val met by Met.people.collectAsState()
    // A stranger goes by the name of their account, or what their device calls itself.
    val arrived = state.arrived.filter { it.at >= openedAt }.map { one ->
        one.stranger?.let { met[it.toHex()] }?.let { one.copy(from = it.name) } ?: one
    }
    val strangers = state.arrived.mapNotNull { it.stranger }
    LaunchedEffect(strangers.size) { Met.look(context, strangers) }
    var asked by remember { mutableStateOf(setOf<String>()) }
    var deleting by remember { mutableStateOf(emptyList<uniffi.sharely_ffi.MailboxEntry>()) }
    // Also those who come through the server: browsers, and phones on other networks.
    val rooms by Rooms.state.collectAsState()
    val notSaved by Rooms.notSaved.collectAsState()
    val here = remember { Any() }
    DisposableEffect(state.knownOnly) {
        Rooms.enter(context, here, receiving = true)
        onDispose { Rooms.leave(here) }
    }
    val fromRooms = rooms?.files.orEmpty().filter { !it.sent && it.at.toLong() * 1000 >= openedAt - 1000 }
    val connected = incoming != null || arrived.isNotEmpty() || fromRooms.isNotEmpty()
    // It only shows the progress outside the app, so receiving works without it too.
    val notifications = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}

    DisposableEffect(vm) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = vm.onTransferResult(intent)
        }
        context.registerTransferReceiver(receiver)
        onDispose {
            context.unregisterReceiver(receiver)
            TransferService.stopWaiting()
        }
    }
    LaunchedEffect(vm) {
        vm.look()
        if (Build.VERSION.SDK_INT >= 33) notifications.launch(Manifest.permission.POST_NOTIFICATIONS)
    }
    // Also after a change of the rule, which ends the wait.
    LaunchedEffect(state.knownOnly, waiting) {
        if (waiting) return@LaunchedEffect
        // Without Wi-Fi it ends at once each time, so not without a pause.
        if (state.isError) delay(RETRY_MILLIS)
        vm.listen()
    }

    StayLit(waiting || state.fetching)
    Column(Modifier.fillMaxSize()) {
        TopLine(if (connected) "Connected" else "Receive", onClose, close = true) {
            if (arrived.isNotEmpty()) Pill("Send to more", Icons.Add) {
                onPassOn(arrived.map { PickedFile(Uri.fromFile(it.file), it.name, it.file.length(), it.mediaType) })
            }
        }
        Page {
            if (connected) {
                if (incoming != null || arrived.isNotEmpty()) Transfer(incoming, arrived, chats) else FromRooms(fromRooms)
            } else {
                Column(Modifier.fillMaxWidth().card().padding(8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Radar(emptyList(), looking = waiting)
                }
                Text(
                    if (waiting) "Ready to receive" else "Getting ready…",
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.align(Alignment.CenterHorizontally),
                )
                Hint("On the other phone, tap Send, pick files and tap your picture. Both need the same Wi-Fi.")
            }
            state.message?.let { Hint(it, state.isError) }
            AskAboutFile()
            RoomQuestions(onConnected)

            requests.forEach { request ->
                InfoCard {
                    Text("${request.senderName} wants to send you a file", style = MaterialTheme.typography.titleMedium)
                    Text("It comes straight from their device over the internet.", style = MaterialTheme.typography.bodySmall)
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        Pill("Accept", enabled = !state.fetching) { vm.accept(request) }
                        Pill("Not now", strong = false) { vm.decline(request) }
                    }
                }
            }
            if (state.inbox.isNotEmpty()) {
                val savable = state.inbox.count { it.senderName != null }
                Heading("Waiting for you", if (savable > 1 && !state.fetching) "Save all" else null, vm::fetchAll)
                RowsCard(state.inbox) { entry ->
                    val from = "From ${entry.senderName ?: "an unknown device"}"
                    CardRow(
                        entry.fileName ?: from,
                        listOfNotNull(
                            from.takeIf { entry.fileName != null }, formatBytes(entry.sizeBytes),
                            "Add the sender as a contact first".takeIf { entry.senderName == null },
                        ).joinToString(" · "),
                        start = { KindBadge(entry.fileName?.let { Kind.of(mediaTypeOf(it)) } ?: Kind.FILES) },
                    ) {
                        if (entry.senderName != null) Pill("Save", strong = false, enabled = !state.fetching) { vm.fetch(entry) }
                        IconAction(Icons.Close, "Delete ${entry.fileName ?: "this file"}", { deleting = listOf(entry) }, enabled = !state.fetching)
                    }
                }
                if (state.inbox.size > 1 && !state.fetching) TextButton(onClick = { deleting = state.inbox }) { Text("Delete all", color = MaterialTheme.colorScheme.error) }
            }
            if (connected) {
                Heading("Details", "View all", onAll)
                incoming?.let { now ->
                    Column(Modifier.fillMaxWidth().card()) {
                        FileRow(
                            "Receiving a file",
                            strong = formatBytes(now.done.toULong()),
                            detail = " / ${formatBytes(now.total.toULong())}" + if (held) " · Paused" else "",
                            progress = now.fraction,
                            picture = { Badge(Icons.Receive, Tint.green, MaterialTheme.shapes.extraSmall, 60.dp, Tint.greenInk) },
                        ) {
                            IconAction(if (held) Icons.Play else Icons.Pause, if (held) "Go on" else "Pause", { TransferService.pause(!held) })
                            IconAction(Icons.Close, "Stop receiving", { TransferService.cancel(context) })
                        }
                    }
                }
                arrived.groupBy { it.from }.forEach { (from, files) ->
                    Column(Modifier.fillMaxWidth().card()) {
                        PartyLine(sender(from, chats), files.first().at)
                        files.forEach { one ->
                            HorizontalDivider(Modifier.padding(horizontal = 14.dp), color = MaterialTheme.colorScheme.outlineVariant)
                            FileRow(
                                one.name,
                                strong = null,
                                detail = formatBytes(one.file.length().toULong()) + if (one.inDownloads) "" else " · Could not be put in Downloads. It is kept in the app; save a copy under View all.",
                                isError = !one.inDownloads,
                                picture = { FilePicture(PickedFile(Uri.fromFile(one.file), one.name, one.file.length(), one.mediaType), 60.dp) },
                            ) { Box(Modifier.padding(end = 8.dp)) { Pill("Open", strong = false) { context.openReceived(one.file, one.name) } } }
                        }
                    }
                }
                if (fromRooms.isNotEmpty()) Column(Modifier.fillMaxWidth().card()) { fromRooms.forEach { RoomFileRow(it, it.id !in notSaved) } }
                if (Build.VERSION.SDK_INT >= 29 && arrived.any { it.inDownloads }) Hint("Saved by itself in Downloads, in the folder Sharely")
                // As on the website: whoever just sent something can become a friend with one tap.
                val people = chats?.people?.people.orEmpty().map { it.userId }
                arrived.mapNotNull { one -> one.stranger?.let { met[it.toHex()] } }
                    .filter { it.userId != null && it.userId !in people && it.userId !in asked }
                    .distinctBy { it.userId }
                    .forEach { one -> AddFriend(one) { asked = asked + one.userId.orEmpty() } }
                rooms?.peers.orEmpty()
                    .filter { peer -> peer.username != null && peer.kind == uniffi.sharely_ffi.NearbyKind.STRANGER && !peer.isFriend && fromRooms.any { it.peerId == peer.id } && peer.username !in asked }
                    .forEach { peer ->
                        AddFriend(MetPerson(ByteArray(0), null, peer.username!!, peer.avatar)) { asked = asked + peer.username!! }
                    }
            }

            ReceiveCode()
            WhoCanSend(state.knownOnly, vm::setKnownOnly)
        }
    }
    if (deleting.isNotEmpty()) {
        ConfirmDialog(
            title = if (deleting.size == 1) "Delete ${deleting[0].fileName ?: "this file"}?" else "Delete all ${deleting.size} files?",
            text = "They were not saved on this phone, and cannot be brought back from here.".let { if (deleting.size == 1) it.replace("They were", "It was") else it },
            confirm = "Delete",
            onConfirm = {
                vm.delete(deleting)
                deleting = emptyList()
            },
            onDismiss = { deleting = emptyList() },
        )
    }
}

/** Who finds this phone nearby: everyone, whose files are asked about first, or people the user knows. */
@Composable
fun WhoCanSend(knownOnly: Boolean, onChange: (Boolean) -> Unit) {
    InfoCard {
        Text("Who can send to you", style = MaterialTheme.typography.titleSmall)
        Segments(listOf("Everyone nearby", "People I know"), if (knownOnly) 1 else 0) { onChange(it == 1) }
        Text(
            if (knownOnly) "Only your devices, friends and contacts can send. Others on this Wi-Fi are refused."
            else "Your devices, friends and contacts send at once. For anyone else on this Wi-Fi you are asked first.",
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

/** The same for files that come through the server. */
@Composable
private fun FromRooms(files: List<uniffi.sharely_ffi.NearbyFile>) {
    val moving = files.filter { it.status == uniffi.sharely_ffi.NearbyFileStatus.MOVING || it.status == uniffi.sharely_ffi.NearbyFileStatus.WAITING }
    val done = files.count { it.status == uniffi.sharely_ffi.NearbyFileStatus.DONE }
    val speed = moving.sumOf { it.bytesPerSecond.toLong() }
    ConnectedCard(
        from = files.distinctBy { it.who }.map { Party(it.who, it.avatar) },
        to = listOf(Party("You", myFace())),
        moving = moving.isNotEmpty(),
        icon = if (moving.isEmpty() && done > 0) Icons.Done else Icons.Receive,
        status = if (moving.isNotEmpty()) "Receiving files" else if (done > 0) "Received. Ready for more files" else "Not received",
        items = "$done of ${files.size}",
        size = formatBytes(files.sumOf { it.sizeBytes }),
        speed = if (moving.isEmpty()) "–" else if (speed > 0) "${formatBytes(speed.toULong())}/s" else "…",
    )
}

/** Who sends to the user, and how far it is. */
@Composable
private fun Transfer(incoming: Incoming?, arrived: List<Arrived>, chats: ChatList?) {
    val bytes = arrived.sumOf { it.file.length() }
    ConnectedCard(
        from = listOf(arrived.firstOrNull()?.let { sender(it.from, chats) } ?: Party("Sender", null)),
        to = listOf(Party("You", myFace())),
        moving = incoming != null,
        icon = if (incoming == null) Icons.Done else Icons.Receive,
        status = if (incoming == null) "Received. Ready for more files" else "Receiving files",
        items = if (incoming == null) "${arrived.size}" else "${arrived.size + 1}",
        size = if (incoming == null) formatBytes(bytes.toULong()) else "${formatBytes(incoming.done.toULong())} / ${formatBytes(incoming.total.toULong())}",
        speed = when {
            incoming == null -> "Done"
            incoming.bytesPerSecond > 0 -> "${formatBytes(incoming.bytesPerSecond.toULong())}/s"
            else -> "…"
        },
    )
}

private fun sender(name: String, chats: ChatList?) =
    Party(name.replaceFirstChar(Char::uppercase), chats?.people?.people?.firstOrNull { it.name == name }?.avatar)

/** Show a received file in the app the phone has for it. */
fun Context.openReceived(file: java.io.File, name: String) {
    runCatching { viewFile(ReceivedFile(file, mediaTypeOf(name), name)) }.onFailure {
        toast(
            if (Build.VERSION.SDK_INT >= 29) "No app on this phone opens this file. It is in Downloads, in the folder Sharely."
            else "No app on this phone opens this file.",
        )
    }
}

/** Offer to ask someone who is no friend yet. [onDone] when it was answered either way. */
@Composable
fun AddFriend(person: MetPerson, onDone: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    Column(Modifier.fillMaxWidth().card()) {
        CardRow("Add ${person.name} as a friend?", "Then you can send to each other anywhere, and chat", start = { Face(person.avatar, person.name, 44.dp) })
        Row(Modifier.padding(start = 14.dp, end = 14.dp, bottom = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Pill("Add friend", enabled = !state.busy) {
                scope.perform(state, "Asking…") {
                    io { Sharely.get(context).client.askPerson(person.name) }
                    runCatching { Chats.refresh(context.applicationContext) }
                    context.toast("Request sent to ${person.name}.")
                    onDone()
                    null
                }
            }
            Pill("Not now", strong = false, onClick = onDone)
        }
        StatusLine(state)
    }
}
