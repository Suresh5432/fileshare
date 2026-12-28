package dev.sharely.android

import android.os.Environment
import android.os.StatFs
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import java.io.File
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.TransferDirection
import uniffi.sharely_ffi.TransferRecord

/** The first screen: what to send, what went before, and the two big buttons. */
@Composable
fun HomeScreen(sharely: Sharely, onKind: (Kind) -> Unit, onOpen: (Screen) -> Unit, onScan: () -> Unit, onChat: (String) -> Unit, onSendTo: (Receiver?) -> Unit) {
    val context = LocalContext.current
    val sending by Outgoing.sending.collectAsState()
    val changes by Chats.changes.collectAsState()
    val chats by Chats.list.collectAsState()
    var recent by remember { mutableStateOf<List<TransferRecord>?>(null) }
    var contacts by remember { mutableStateOf<List<ContactInfo>>(emptyList()) }
    val met by Met.people.collectAsState()
    var picked by remember { mutableStateOf<RecentPerson?>(null) }
    // Who the devices are that are no contacts: their accounts' names, if they have any.
    LaunchedEffect(recent) {
        Met.look(context, recent.orEmpty().filter { it.succeeded && it.peerName == null }.map { it.peerDeviceId })
    }
    LaunchedEffect(changes, sending?.running) {
        runCatching { io { sharely.client.transferHistory(200u) } }.onSuccess { recent = it }
        runCatching { io { sharely.client.listContacts() } }.onSuccess { contacts = it }
    }

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(horizontal = 18.dp), verticalAlignment = Alignment.CenterVertically) {
            Image(painterResource(R.drawable.ic_sharely_logo), contentDescription = null, modifier = Modifier.size(34.dp).clip(MaterialTheme.shapes.extraSmall))
            Text(
                "Sharely",
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f).padding(start = 10.dp).semantics { heading() },
            )
            BellButton { onOpen(Screen.NOTICES) }
            Pill("Scan", Icons.Scan, onClick = onScan)
        }
        Page(Modifier.weight(1f)) {
            Column(Modifier.fillMaxWidth().card().padding(vertical = 14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row { for (kind in listOf(Kind.IMAGES, Kind.VIDEOS, Kind.DOCS)) Category(kind.label, kind.icon, kind.color, Modifier.weight(1f)) { onKind(kind) } }
                Row {
                    Category(Kind.MUSIC.label, Kind.MUSIC.icon, Kind.MUSIC.color, Modifier.weight(1f)) { onKind(Kind.MUSIC) }
                    Category("Notes", Icons.Note, Color(0xFFD63A31), Modifier.weight(1f)) { onOpen(Screen.NOTES) }
                    Category(Kind.FILES.label, Kind.FILES.icon, Kind.FILES.color, Modifier.weight(1f)) { onKind(Kind.FILES) }
                }
            }
            sending?.takeIf { it.running }?.let { now ->
                Column(Modifier.fillMaxWidth().card()) {
                    CardRow(
                        "Sending to ${namesOf(now.people.map { it.name })}", "${now.sent} of ${now.files.size} files",
                        onClick = { onOpen(Screen.SENDING) },
                        progress = if (now.total == 0L) 0f else (now.done.toFloat() / now.total).coerceIn(0f, 1f),
                        start = { Face(now.to.avatar, now.to.name, 44.dp) },
                    ) { Drawing(Icons.Next, 18.dp) }
                }
            }
            val before = recent.orEmpty()
            val people = remember(recent, chats, contacts, met) { recentPeople(before, chats, contacts, met) }
            if (people.isNotEmpty()) {
                Heading("Recent people")
                RecentPeople(people) { picked = it }
            }
            Heading("Recent files", if (before.isEmpty()) null else "See all") { onOpen(Screen.HISTORY) }
            if (before.isEmpty()) {
                Box(Modifier.fillMaxWidth().card().padding(vertical = 26.dp)) { Hint(if (recent == null) "…" else "What you send and receive shows here.") }
            } else {
                RowsCard(before.take(3)) { TransferRow(it, onClick = { onOpen(Screen.HISTORY) }) }
            }
            Heading("More ways to share")
            Column(Modifier.fillMaxWidth().card()) {
                LinkRow("Connect with others", Icons.People, Tint.green, Tint.greenInk, "Phones and computers send to each other") { onOpen(Screen.CONNECTION) }
                LinkRow("Share with a link", Icons.Link, Tint.blue, Tint.blueInk, "For anyone, no app needed") { onOpen(Screen.LINKS) }
            }
            val space = remember { runCatching { StatFs(Environment.getDataDirectory().path) }.getOrNull() }
            space?.let {
                Column(Modifier.fillMaxWidth().card()) {
                    CardRow(
                        "Phone storage", "${formatBytes(it.availableBytes.toULong())} free of ${formatBytes(it.totalBytes.toULong())}",
                        start = { Badge(Icons.Phone, Tint.green, MaterialTheme.shapes.extraSmall, tint = Tint.greenInk) },
                    )
                }
            }
        }
        picked?.let { one ->
            // As the list knows them now: a request may have been sent meanwhile.
            PersonSheet(
                one, chats,
                onSend = {
                    picked = null
                    onSendTo(it)
                },
                onChat = {
                    picked = null
                    onChat(it)
                },
                onSignIn = {
                    picked = null
                    onOpen(Screen.ACCOUNT)
                },
                onDismiss = { picked = null },
            )
        }
        Row(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            BigButton("Send", Icons.Send, SendBlue, Modifier.weight(1f)) { onKind(Kind.IMAGES) }
            BigButton("Receive", Icons.Receive, ReceiveGreen, Modifier.weight(1f)) { onOpen(Screen.RECEIVE) }
        }
    }
}

@Composable
private fun Category(label: String, icon: ImageVector, color: Color, modifier: Modifier, onClick: () -> Unit) {
    Column(
        modifier.clip(MaterialTheme.shapes.small).clickable(role = Role.Button, onClick = onClick).padding(vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        Badge(icon, color, CircleShape, 56.dp)
        Text(label, style = MaterialTheme.typography.titleSmall)
    }
}

/** One line of the history. */
@Composable
fun TransferRow(
    transfer: TransferRecord,
    onClick: (() -> Unit)? = null,
    /** Whether it is one of the chosen ones, while the user chooses several; null otherwise. */
    selected: Boolean? = null,
    onHold: (() -> Unit)? = null,
    end: @Composable () -> Unit = {},
) {
    val sent = transfer.direction == TransferDirection.SENT
    val name = transfer.fileName.ifEmpty { "Unknown file" }
    val met by Met.people.collectAsState()
    val about = describe(transfer, met[transfer.peerDeviceId.toHex()]?.name)
    // The app's own copy can be gone while the list still remembers the file.
    val gone = !sent && transfer.succeeded && transfer.path?.let { !File(it).isFile } == true
    CardRow(
        name,
        if (gone) "No longer in the app · $about" else if (transfer.succeeded) about else "${if (sent) "Not sent" else "Not received"}: ${transfer.error ?: "unknown error"}",
        onClick,
        isError = !transfer.succeeded,
        onHold = onHold,
        start = {
            if (selected != null) {
                androidx.compose.material3.Checkbox(selected, null)
                return@CardRow
            }
            val path = transfer.path?.let(::File)?.takeIf { it.isFile }
            if (path == null) KindBadge(Kind.of(mediaTypeOf(name)))
            else FilePicture(PickedFile(android.net.Uri.fromFile(path), name, transfer.sizeBytes.toLong(), mediaTypeOf(name)))
        },
    ) {
        if (transfer.succeeded) Drawing(if (sent) Icons.Up else Icons.Receive, 18.dp, MaterialTheme.colorScheme.onSurfaceVariant)
        end()
    }
}
