package dev.sharely.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import uniffi.sharely_ffi.AccountDeviceInfo
import uniffi.sharely_ffi.ChatList
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.NearbyKind
import uniffi.sharely_ffi.NearbyLink
import uniffi.sharely_ffi.PeerInfo
import uniffi.sharely_ffi.RecipientGroupInfo

/** Everyone files can go to who is not in a chat. */
private class Others(val devices: List<AccountDeviceInfo>, val contacts: List<ContactInfo>, val groups: List<RecipientGroupInfo>)

/**
 * People nearby on a radar, then friends, groups and the user's own devices: one tap sends.
 * With [invite] the files on their way go to them too, without it the chosen ones.
 */
@Composable
fun SendToScreen(sharely: Sharely, selection: Selection, onBack: () -> Unit, onSending: () -> Unit, onLink: () -> Unit, onScan: () -> Unit, onSignIn: () -> Unit, invite: Boolean = false) {
    val send = if (invite) "Invite" else "Send"
    val context = LocalContext.current
    val chats by Chats.list.collectAsState()
    val sending by Outgoing.sending.collectAsState()
    var peers by remember { mutableStateOf<List<PeerInfo>>(emptyList()) }
    var others by remember { mutableStateOf<Others?>(null) }
    /** Who gets the files once the user confirms that they are the right ones. */
    var strangers by remember { mutableStateOf<List<Receiver>>(emptyList()) }
    val rooms by Rooms.state.collectAsState()
    val here = remember { Any() }
    DisposableEffect(here) {
        Rooms.enter(context, here, receiving = false)
        onDispose { Rooms.leave(here) }
    }
    var direct by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    /** Why nobody nearby can be found, while that lasts. */
    var unreachable by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(Unit) {
        others = runCatching {
            io {
                Others(
                    sharely.client.ownAccount()?.devices.orEmpty().filterNot { it.isThisDevice },
                    sharely.client.listContacts(),
                    sharely.client.listRecipientGroups(),
                )
            }
        }.getOrNull()
    }
    val owner = LocalLifecycleOwner.current
    LaunchedEffect(owner) {
        owner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            // A device that misses one look is not gone yet.
            var missed = 0
            while (true) {
                val found = try {
                    io { context.withMulticastLock { sharely.client.discoverPeers(900u) } }
                        // It may still be waiting for files itself.
                        .filterNot { it.deviceId.contentEquals(TransferService.nearbyId) }.also { unreachable = null }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    unreachable = error.userMessage()
                    emptyList()
                }
                missed = if (found.isEmpty()) missed + 1 else 0
                if (found.isNotEmpty() || missed > 2) peers = found
                delay(600)
            }
        }
    }

    fun send(to: Receiver) {
        if (invite) {
            if (Outgoing.invite(context, to)) onSending() else problem = "${to.name} gets these files already."
            return
        }
        if (Outgoing.start(context, selection.files.toList(), to)) {
            selection.files.clear()
            onSending()
        } else {
            problem = "Something is still being sent. Wait for it to finish, or stop it first."
        }
    }
    fun ask(to: Receiver) = if (to.isStranger) strangers = listOf(to) else send(to)
    // On the same Wi-Fi the phones find each other by themselves, and are faster that way.
    val near: List<Receiver> = peers.map { nearby(it, chats) } +
        rooms?.peers.orEmpty().filter { one -> peers.none { it.isSame(one) } }.map {
            Receiver.InRoom(it.name, it.avatar, it.id, known = it.kind != NearbyKind.STRANGER || it.link == NearbyLink.CONNECTED)
        }
    fun sendAll(to: List<Receiver>) {
        if (Outgoing.start(context, selection.files.toList(), to)) {
            selection.files.clear()
            onSending()
        } else {
            problem = "Something is still being sent. Wait for it to finish, or stop it first."
        }
    }

    Column(Modifier.fillMaxSize()) {
        TopLine(if (invite) "Invite people" else "Send to", onBack) { Pill("Scan", Icons.Scan, onClick = onScan) }
        Page {
            Column(Modifier.fillMaxWidth().card().padding(8.dp)) {
                Radar(near.map { OnRadar(it.name, it.avatar) { ask(it) } }, looking = true)
            }
            Hint(
                if (near.isEmpty()) "Looking for people nearby. Ask them to open Sharely and tap Receive, or to open sharely.shop on a computer."
                else if (invite) "Tap a picture to send them the same files." else "Tap a picture to send.",
            )
            if (!invite && near.size > 1) Pill("Send to all ${near.size}", Icons.People) { if (near.any { it.isStranger }) strangers = near else sendAll(near) }
            // Without a Wi-Fi of its own the server may still know who is near.
            (problem ?: unreachable.takeIf { near.isEmpty() })?.let { Hint(it, isError = true) }
            if (!invite && sending?.running == true) Pill("See what is being sent", Icons.Up, strong = false, onClick = onSending)

            if (rooms != null) SeekCode()

            val friends = chats?.chats.orEmpty().filter { it.canWrite && !it.blocked }
            if (friends.isNotEmpty()) {
                Heading("Friends and groups")
                RowsCard(friends) { chat ->
                    val group = chat.group
                    val joined = group?.members?.count { it.accepted && !it.isMe }
                    CardRow(
                        chat.name,
                        when {
                            joined != null -> "Group · $joined ${if (joined == 1) "other person" else "other people"}"
                            chat.online -> "Online"
                            else -> "Gets it when they are back"
                        },
                        start = { Face(chat.avatar, chat.name, 44.dp, online = chat.online) },
                    ) { Pill(send, strong = false, enabled = joined != 0) { send(Receiver.InChat(chat.name, chat.avatar, chat.key)) } }
                }
            } else if (chats == null) {
                Column(Modifier.fillMaxWidth().card()) {
                    CardRow("Send to friends far away", "Sign in to send to anyone, wherever they are", onSignIn, start = { Badge(Icons.People, ButtonBlue, CircleShape) })
                }
            }

            val known = others
            if (known != null && known.devices.isNotEmpty()) {
                Heading("My devices")
                RowsCard(listOf(Unit)) {
                    CardRow(
                        "My other devices", known.devices.joinToString { it.name },
                        start = { Badge(Icons.Phone, Kind.FILES.color, CircleShape, 44.dp) },
                    ) { Pill(send, strong = false) { send(Receiver.MyDevices) } }
                }
            }
            // A friend is among the contacts too.
            val names = friends.map { it.name }.toSet()
            val contacts = known?.contacts.orEmpty().filterNot { it.name in names }
            if (contacts.isNotEmpty() || known?.groups?.isNotEmpty() == true) {
                Heading("Contacts")
                RowsCard(contacts.map(Receiver::ToContact) + known?.groups.orEmpty().map(Receiver::ToContacts)) { to ->
                    CardRow(to.name, if (to is Receiver.ToContacts) "Contact group" else null, start = { Face(null, to.name, 44.dp) }) {
                        Pill(send, strong = false) { send(to) }
                    }
                }
            }

            Heading("Other ways")
            Column(Modifier.fillMaxWidth().card()) {
                LinkRow("Someone else? Make a link", Icons.Link, Tint.blue, Tint.blueInk, "For one file at a time, no app needed", onLink)
                val straight = known?.let { all ->
                    all.devices.map { Receiver.Direct("My ${it.name}", it.deviceId) } + all.contacts.flatMap { contact ->
                        contact.devices.filterNot { it.revoked }.map { Receiver.Direct("${contact.name} (${it.name})", it.deviceId) }
                    }
                }.orEmpty()
                if (straight.isNotEmpty()) {
                    LinkRow(
                        "Straight to one device", Icons.Phone, Tint.green, Tint.greenInk,
                        "Over the internet, not stored on the server", { direct = !direct },
                    )
                    if (direct) {
                        Hint(
                            "They have to accept each file within ${INTERNET_WAIT_SECONDS / 60} minutes. If the two devices cannot " +
                                "connect directly, a public relay passes on the encrypted data. It sees both internet addresses, not the file.",
                        )
                        straight.forEach { to ->
                            CardRow(to.name, start = { Face(null, to.name, 38.dp) }) { Pill(send, strong = false) { send(to) } }
                        }
                    }
                }
            }
            Box(Modifier.padding(6.dp))
        }
    }

    if (strangers.isNotEmpty()) {
        val to = strangers.first()
        val several = strangers.size > 1
        AlertDialog(
            onDismissRequest = { strangers = emptyList() },
            title = { Text(if (several) "Send to all ${strangers.size}?" else "Send to a device you do not know?") },
            text = {
                Text(
                    if (several) "They are ${namesOf(strangers.map { it.name })}. You do not know them all, and nothing proves the names they give. Send only if they are the people beside you."
                    else if (to is Receiver.InRoom) "It calls itself ${to.name}. Send only if you know whose device it is."
                    else if (to.name == "Unknown device") "Sharely cannot check whose device this is. Send only if the person is beside you."
                    else "It calls itself ${to.name}, but Sharely cannot check whose device this is. Send only if the person is beside you.",
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    val all = strangers
                    strangers = emptyList()
                    if (several) sendAll(all) else send(to)
                }) { Text("Send") }
            },
            dismissButton = { TextButton(onClick = { strangers = emptyList() }) { Text("Cancel") } },
        )
    }
}

/** Who a device on the radar is, and what it has to prove when the files go. */
private fun nearby(peer: PeerInfo, chats: ChatList?): Receiver.Nearby {
    val contact = peer.contactId
    return Receiver.Nearby(
        name = peer.name ?: peer.saidName ?: "Unknown device",
        avatar = faceOf(peer, chats),
        device = peer.deviceId,
        address = peer.address,
        trust = when {
            peer.isOwnDevice -> Trust.Mine
            contact != null -> Trust.Contact(contact)
            else -> Trust.Anyone
        },
    )
}

/** A friend's contact has the friend's name, with the device after it when they have several. */
fun faceOf(peer: PeerInfo, chats: ChatList?): UShort? =
    chats?.people?.people?.firstOrNull { it.name == peer.name || peer.name?.startsWith("${it.name} (") == true }?.avatar

