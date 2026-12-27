package dev.sharely.android

import android.text.format.DateUtils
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
import uniffi.sharely_ffi.TransferRecord
import uniffi.sharely_ffi.TransferRoute

/** Someone files went to or came from. [chat] is where to write to them, for a friend or a group. */
data class RecentPerson(val name: String, val atUnix: Long, val chat: ChatInfo?)

/** Whom the user shared with last, each once, newest first. All devices without a name count as one. */
fun recentPeople(history: List<TransferRecord>, chats: ChatList?, contacts: List<ContactInfo>): List<RecentPerson> =
    history.filter { it.succeeded && it.route != TransferRoute.LINK }
        .map { transfer ->
            // The device says it for sure; a name only if one chat alone has it.
            val account = contacts.firstOrNull { contact ->
                contact.devices.any { it.deviceId.isNotEmpty() && it.deviceId.contentEquals(transfer.peerDeviceId) }
            }?.userId?.toHex()
            val chat = chats?.chats?.firstOrNull { it.key == account }
                ?: chats?.chats?.filter { it.name == transfer.peerName }?.singleOrNull()
            RecentPerson(chat?.name ?: transfer.peerName ?: "Unknown device", transfer.atUnix, chat)
        }
        .filter { it.chat?.blocked != true }
        .distinctBy { it.chat?.key ?: it.name }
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
                Face(one.chat?.avatar, one.name, 56.dp, online = one.chat?.online == true)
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
