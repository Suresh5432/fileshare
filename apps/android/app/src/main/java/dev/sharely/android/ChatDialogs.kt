package dev.sharely.android

import android.content.Context
import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.sharely_ffi.ChatInfo
import uniffi.sharely_ffi.ChatMessage
import uniffi.sharely_ffi.ChatSettings
import uniffi.sharely_ffi.PersonState
import uniffi.sharely_ffi.PublicGroup
import uniffi.sharely_ffi.SharedGroup
import uniffi.sharely_ffi.StickerPicture
import uniffi.sharely_ffi.chatEmoji
import uniffi.sharely_ffi.chatReactions
import uniffi.sharely_ffi.stickers

fun Context.toast(text: String) = Toast.makeText(this, text, Toast.LENGTH_LONG).show()

/** A dialog with things to set, whose [yes] does them. No [yes], no button for it. */
@Composable
fun FormDialog(
    title: String,
    yes: String?,
    onYes: () -> Unit,
    onDismiss: () -> Unit,
    enabled: Boolean = true,
    state: ActionState? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                content()
                state?.let { StatusLine(it) }
            }
        },
        confirmButton = { if (yes != null) TextButton(enabled = enabled, onClick = onYes) { Text(yes) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(if (yes == null) "Close" else "Cancel") } },
    )
}

@Composable
fun CheckRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().clickable { onChange(!checked) }, verticalAlignment = Alignment.CenterVertically) {
        Checkbox(checked = checked, onCheckedChange = onChange)
        Text(label)
    }
}

/** React to a message, edit it or delete it. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun MessageDialog(vm: ChatsViewModel, chat: ChatInfo, message: ChatMessage, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val client = Sharely.get(context).client
    var editing by remember { mutableStateOf<String?>(null) }
    fun act(working: String, block: () -> Unit) {
        onDismiss()
        vm.act(context, working) {
            io(block)
            null
        }
    }
    val words = editing
    FormDialog(
        title = if (words == null) "Message" else "Edit message",
        yes = if (words == null) null else "Save",
        enabled = !words.isNullOrBlank(),
        onYes = { act("Saving…") { client.editChatMessage(chat.key, message.messageId, words.orEmpty()) } },
        onDismiss = onDismiss,
    ) {
        if (words != null) {
            OutlinedTextField(value = words, onValueChange = { editing = it }, modifier = Modifier.fillMaxWidth())
            return@FormDialog
        }
        if (chat.canWrite) {
            FlowRow {
                chatReactions().forEach { emoji ->
                    val mine = message.reactions.any { it.mine && it.emoji == emoji }
                    TextButton(onClick = {
                        act("Reacting…") { client.reactToMessage(chat.key, message.messageId, if (mine) null else emoji) }
                    }) { Text(if (mine) "$emoji✓" else emoji, fontSize = 22.sp) }
                }
            }
        }
        message.reactions.forEach { Text("${it.emoji} ${it.name}", style = MaterialTheme.typography.bodyMedium) }
        val picture = message.sticker?.picture
        if (picture != null && !message.mine) {
            TextButton(onClick = { act("Keeping the sticker…") { client.addOwnSticker(picture, message.sticker?.words) } }) { Text("Keep this sticker") }
        }
        val text = message.text
        if (text != null) {
            TextButton(onClick = {
                context.copyText("Message", text)
                onDismiss()
            }) { Text("Copy") }
            if (message.mine && chat.canWrite) TextButton(onClick = { editing = text }) { Text("Edit") }
        }
        TextButton(onClick = { act("Deleting…") { client.deleteChatMessage(message.messageId, false) } }) { Text("Delete for me") }
        if (message.mine) {
            TextButton(onClick = { act("Deleting…") { client.deleteChatMessage(message.messageId, true) } }) {
                Text("Delete for everyone", color = MaterialTheme.colorScheme.error)
            }
        }
    }
}

@Composable
internal fun ChatSettingsDialog(vm: ChatsViewModel, onDismiss: () -> Unit) {
    val context = LocalContext.current
    ChatLook.load(context)
    val client = Sharely.get(context).client
    val chats by Chats.list.collectAsState()
    var settings by remember { mutableStateOf<ChatSettings?>(null) }
    var seen by remember { mutableStateOf(chats?.showsSeen ?: true) }
    var online by remember { mutableStateOf(chats?.showsOnline ?: true) }
    LaunchedEffect(Unit) { settings = runCatching { io { client.chatSettings() } }.getOrNull() }
    val now = settings ?: return
    FormDialog("Chat settings", yes = "Save", onDismiss = onDismiss, onYes = {
        onDismiss()
        vm.act(context, "Saving…") {
            io {
                client.setChatSettings(now)
                client.setChatShown(seen, online)
            }
            "Saved."
        }
    }) {
        CheckRow("Save files automatically", now.saveFiles) { settings = now.copy(saveFiles = it) }
        Text("Files from friends and groups go to Downloads, in the folder Sharely.", style = MaterialTheme.typography.bodySmall)
        Text("Text size")
        Segments(ChatLook.sizes, ChatLook.size) { ChatLook.set(context, size = it) }
        Text("Background")
        Segments(ChatLook.looks, ChatLook.look) { ChatLook.set(context, look = it) }
        CheckRow("Sound for new messages while Sharely is open", ChatLook.sound) { ChatLook.set(context, sound = it) }
        CheckRow("Show what was written in notifications", now.showWords) { settings = now.copy(showWords = it) }
        CheckRow("Show others when I have seen a message", seen) { seen = it }
        CheckRow("Show friends when I am online", online) { online = it }
        Text("If you hide one of these two, you do not see it of others either.", style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
internal fun NewGroupDialog(vm: ChatsViewModel, onMade: (String) -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val chats by Chats.list.collectAsState()
    val friends = chats?.people?.people.orEmpty().filter { it.state == PersonState.FRIEND && !it.blocked }
    var name by remember { mutableStateOf("") }
    var public by remember { mutableStateOf(false) }
    var adminOnly by remember { mutableStateOf(false) }
    val chosen = remember { mutableStateListOf<String>() }
    FormDialog("New group", yes = "Create", enabled = name.isNotBlank(), onDismiss = onDismiss, onYes = {
        onDismiss()
        vm.act(context, "Creating…") {
            val made = io { Sharely.get(context).client.createSharedGroup(name.trim(), chosen.toList(), public, adminOnly) }
            Chats.refresh(context)
            onMade("group:$made")
            null
        }
    }) {
        OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("Group name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        GroupRules(public, { public = it }, adminOnly, { adminOnly = it })
        if (friends.isEmpty()) Text("You can invite friends later.") else Text("Invite:")
        friends.forEach { friend ->
            CheckRow(friend.name, friend.userId in chosen) { if (it) chosen.add(friend.userId) else chosen.remove(friend.userId) }
        }
    }
}

@Composable
private fun GroupRules(public: Boolean, onPublic: (Boolean) -> Unit, adminOnly: Boolean, onAdminOnly: (Boolean) -> Unit) {
    CheckRow("Public: my friends can find and join it", public, onPublic)
    CheckRow("Only I can write in it", adminOnly, onAdminOnly)
}

/** Who is in a group, and for its admin, who can join and write. */
@Composable
internal fun GroupDialog(vm: ChatsViewModel, group: SharedGroup, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val client = Sharely.get(context).client
    val chats by Chats.list.collectAsState()
    var public by remember { mutableStateOf(group.public) }
    var adminOnly by remember { mutableStateOf(group.adminOnly) }
    val invited = remember { mutableStateListOf<String>() }
    val others = chats?.people?.people.orEmpty().filter { person ->
        person.state == PersonState.FRIEND && group.members.none { it.userId == person.userId }
    }
    fun act(working: String, block: () -> Unit) {
        onDismiss()
        vm.act(context, working) {
            io(block)
            null
        }
    }
    FormDialog(group.name, yes = if (group.isAdmin) "Save" else null, onDismiss = onDismiss, onYes = {
        act("Saving…") {
            if (public != group.public || adminOnly != group.adminOnly) client.changeSharedGroup(group.groupId, public, adminOnly)
            if (invited.isNotEmpty()) client.inviteToGroup(group.groupId, invited.toList())
        }
    }) {
        if (group.isAdmin) GroupRules(public, { public = it }, adminOnly, { adminOnly = it })
        group.members.forEach { member ->
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Face(member.avatar, member.name, 36.dp)
                Column(Modifier.weight(1f)) {
                    Text(if (member.isMe) "You" else member.name)
                    Text(if (member.isAdmin) "Admin" else if (member.accepted) "Member" else "Invited", style = MaterialTheme.typography.bodySmall)
                }
                if (group.isAdmin && !member.isMe) {
                    TextButton(onClick = { act("Removing…") { client.leaveGroup(group.groupId, member.userId) } }) {
                        Text("Remove", color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        }
        if (group.isAdmin && others.isNotEmpty()) {
            Text("Invite friends:")
            others.forEach { friend ->
                CheckRow(friend.name, friend.userId in invited) { if (it) invited.add(friend.userId) else invited.remove(friend.userId) }
            }
        }
    }
}

/** Public groups of friends. */
@Composable
internal fun FindGroupDialog(vm: ChatsViewModel, onJoined: (String) -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val client = Sharely.get(context).client
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var name by remember { mutableStateOf("") }
    var found by remember { mutableStateOf<List<PublicGroup>?>(null) }
    fun search() = scope.perform(state, "Searching…") {
        found = io { client.publicGroups(name.trim()) }
        null
    }
    LaunchedEffect(Unit) { search() }
    FormDialog("Find a group", yes = null, onYes = {}, onDismiss = onDismiss, state = state) {
        Text("Public groups of your friends.")
        OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("Group name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        TextButton(enabled = !state.busy, onClick = { search() }) { Text("Search") }
        found?.forEach { group ->
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Face(null, group.name, 36.dp)
                Column(Modifier.weight(1f)) {
                    Text(group.name)
                    Text("${group.members} joined" + group.admin?.let { " · by $it" }.orEmpty(), style = MaterialTheme.typography.bodySmall)
                }
                TextButton(onClick = {
                    onDismiss()
                    vm.act(context, "Joining…") {
                        io { client.joinGroup(group.groupId) }
                        Chats.refresh(context)
                        onJoined("group:${group.groupId}")
                        null
                    }
                }) { Text("Join") }
            }
        }
        if (found?.isEmpty() == true) Text("Your friends have no public groups with that name.")
    }
}

/** Sharely's stickers, the user's own, and emoji to write with. */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
internal fun StickerSheet(onEmoji: (String) -> Unit, onSticker: (StickerPicture) -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val client = Sharely.get(context).client
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var own by remember { mutableStateOf<List<StickerPicture>>(emptyList()) }
    var picked by remember { mutableStateOf<Uri?>(null) }
    var words by remember { mutableStateOf("") }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { picked = it }
    LaunchedEffect(Unit) { own = runCatching { io { client.ownStickers() } }.getOrDefault(emptyList()) }
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                stickers().forEach { one ->
                    val sticker = StickerPicture(id = one.id, picture = null, words = null)
                    StickerButton(sticker, one.words) { onSticker(sticker) }
                }
                own.forEach { one ->
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        StickerButton(one, one.words ?: "Your sticker") { onSticker(one) }
                        TextButton(onClick = {
                            scope.perform(state, "Removing…") {
                                own = io {
                                    one.picture?.let(client::removeOwnSticker)
                                    client.ownStickers()
                                }
                                null
                            }
                        }) { Text("Remove") }
                    }
                }
            }
            if (picked == null) {
                TextButton(onClick = {
                    picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                }) { Text("Make a sticker from a picture") }
            } else {
                OutlinedTextField(value = words, onValueChange = { words = it.take(24) }, label = { Text("Words on it (optional)") }, singleLine = true)
                WideButton("Make the sticker", enabled = !state.busy, state = state) {
                    scope.perform(state, "Making it…") {
                        val uri = picked ?: return@perform null
                        val text = words.trim()
                        own = io {
                            client.addOwnSticker(context.drawSticker(uri, text), text.ifEmpty { null })
                            client.ownStickers()
                        }
                        picked = null
                        words = ""
                        "Your sticker is ready."
                    }
                }
            }
            StatusLine(state)
            chatEmoji().forEach { group ->
                Text(group.name, style = MaterialTheme.typography.titleSmall)
                FlowRow {
                    group.emoji.forEach { emoji ->
                        Text(emoji, fontSize = 26.sp, modifier = Modifier.clickable { onEmoji(emoji) }.padding(7.dp))
                    }
                }
            }
        }
    }
}

@Composable
private fun StickerButton(sticker: StickerPicture, label: String, onClick: () -> Unit) {
    val image = remember(sticker) { stickerImage(sticker) } ?: return
    Image(image, contentDescription = label, modifier = Modifier.size(82.dp).clickable(onClick = onClick))
}
