package dev.sharely.android

import android.text.format.DateUtils
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalContext
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.sharely_ffi.ChatInfo
import uniffi.sharely_ffi.ChatList
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.MetPerson
import uniffi.sharely_ffi.PersonState
import uniffi.sharely_ffi.TransferRecord
import uniffi.sharely_ffi.TransferRoute

/**
 * Someone files went to or came from. [chat] is where to write to them, for a friend or a
 * group; [met] is what is known of a device that is no contact.
 */
data class RecentPerson(val name: String, val atUnix: Long, val chat: ChatInfo?, val met: MetPerson? = null) {
    val avatar get() = chat?.avatar ?: met?.avatar
    val key get() = chat?.key ?: met?.userId ?: name
}

/** Whom the user shared with last, each once, newest first. All devices without a name count as one. */
fun recentPeople(history: List<TransferRecord>, chats: ChatList?, contacts: List<ContactInfo>, met: Map<String, MetPerson>): List<RecentPerson> =
    history.filter { it.succeeded && it.route != TransferRoute.LINK }
        .map { transfer ->
            // The device says it for sure; a name only if one chat alone has it.
            val account = contacts.firstOrNull { contact ->
                contact.devices.any { it.deviceId.isNotEmpty() && it.deviceId.contentEquals(transfer.peerDeviceId) }
            }?.userId?.toHex()
            val one = met[transfer.peerDeviceId.toHex()]
            val chat = chats?.chats?.firstOrNull { it.key == (account ?: one?.userId) }
                ?: chats?.chats?.filter { it.name == transfer.peerName }?.singleOrNull()
            RecentPerson(chat?.name ?: one?.name ?: transfer.peerName ?: "Unknown", transfer.atUnix, chat, one.takeIf { chat == null })
        }
        .filter { it.chat?.blocked != true }
        .distinctBy { it.key }
        .take(12)

/** Their faces in a row that scrolls sideways. */
@Composable
fun RecentPeople(people: List<RecentPerson>, onPick: (RecentPerson) -> Unit) {
    Row(Modifier.fillMaxWidth().card().horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp, vertical = 12.dp)) {
        people.forEach { one ->
            Column(
                Modifier.width(88.dp).clip(MaterialTheme.shapes.small).clickable(role = Role.Button) { onPick(one) }.padding(vertical = 4.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Face(one.avatar, one.name, 56.dp, online = one.chat?.online == true)
                Text(
                    one.name,
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(start = 4.dp, end = 4.dp, top = 6.dp),
                )
                Text(
                    DateUtils.getRelativeTimeSpanString(
                        one.atUnix * 1000, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS, DateUtils.FORMAT_ABBREV_RELATIVE,
                    ).toString(),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                )
            }
        }
    }
}

/**
 * What to do with someone from the row: send them files, write to them, or ask them to be a
 * friend, so that files can go over the internet too.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PersonSheet(person: RecentPerson, chats: ChatList?, onSend: (Receiver?) -> Unit, onChat: (String) -> Unit, onSignIn: () -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    val chat = person.chat
    val account = person.met?.userId
    val known = chats?.people?.people?.firstOrNull { it.userId == account }
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, bottom = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Face(person.avatar, person.name, 76.dp, online = chat?.online == true)
            Text(person.name, style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Hint(
                when {
                    chat?.group != null -> "Group"
                    chat != null -> if (chat.online) "Friend · Online" else "Friend"
                    known?.state == PersonState.ASKED -> "You asked them to be your friend. They have not answered yet."
                    known?.state == PersonState.ASKS -> "They ask to be your friend."
                    account != null -> "Not a friend yet"
                    person.met != null -> "This is what their device calls itself. It has no Sharely account, or was not signed in."
                    else -> "A device without a name"
                },
            )
            if (chat != null) {
                WideButton("Send files", enabled = chat.canWrite) { onSend(Receiver.InChat(chat.name, chat.avatar, chat.key)) }
                Pill("Open chat", Icons.Chat, strong = false) { onChat(chat.key) }
                Hint("Goes over the internet, so it works wherever they are. On the same Wi-Fi you can also tap Send and pick them on the radar.")
            } else {
                if (account != null && known?.state != PersonState.ASKED) {
                    val accepts = known?.state == PersonState.ASKS
                    WideButton(if (accepts) "Accept as friend" else "Add friend", enabled = !state.busy, state = state) {
                        if (chats == null) return@WideButton onSignIn()
                        scope.perform(state, "Asking…") {
                            val client = Sharely.get(context).client
                            val answer = io { if (accepts) client.acceptPerson(account).let { PersonState.FRIEND } else client.askPerson(person.name) }
                            runCatching { Chats.refresh(context.applicationContext) }
                            if (answer == PersonState.FRIEND) "You are friends now." else "Request sent. Once they accept, you can send to each other anywhere."
                        }
                    }
                }
                StatusLine(state)
                Pill("Send files", Icons.Send, strong = account == null) { onSend(null) }
                Hint(
                    if (account != null) "Until you are friends, files go between you on the same Wi-Fi. Friends can also send over the internet."
                    else "Files go between you on the same Wi-Fi: they tap Receive, you pick them on the radar.",
                )
            }
        }
    }
}
