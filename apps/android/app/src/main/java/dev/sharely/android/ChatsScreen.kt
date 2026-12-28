package dev.sharely.android

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import java.io.File
import java.text.DateFormat
import java.util.Date
import uniffi.sharely_ffi.ChatInfo
import uniffi.sharely_ffi.ChatMessage
import uniffi.sharely_ffi.StickerPicture

/** What is read and typed in the chats; it outlives a visit to another tab. */
/** Something that did not go; what was typed stays in its field instead. */
class NotSent(val chat: String, val what: String, val why: String, val again: () -> Unit)

class ChatsViewModel : ViewModel() {
    val notSent = androidx.compose.runtime.mutableStateListOf<NotSent>()
    val state = ActionState()
    val pages = mutableStateMapOf<String, Pair<List<ChatMessage>, Boolean>>()
    val drafts = mutableStateMapOf<String, String>()

    /** Send [what] to a chat. If it does not go, it waits there to be tried again. */
    fun send(context: android.content.Context, chat: String, what: String, block: suspend () -> Unit) {
        act(context, "Sending $what…") {
            try {
                block()
            } catch (error: Exception) {
                if (error is kotlinx.coroutines.CancellationException) throw error
                lateinit var one: NotSent
                one = NotSent(chat, what, error.userMessage()) {
                    if (!state.busy) {
                        notSent.remove(one)
                        send(context, chat, what, block)
                    }
                }
                notSent.add(one)
            }
            null
        }
    }

    /** Do something, then show what it changed. */
    fun act(context: android.content.Context, working: String, block: suspend () -> String?) {
        val app = context.applicationContext
        viewModelScope.perform(state, working) {
            val said = block()
            Chats.refresh(app)
            said
        }
    }
}

private fun clock(unix: Long): String = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(unix * 1000))
private fun day(unix: Long): String = DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(unix * 1000))

private fun inWords(message: ChatMessage?): String {
    if (message == null) return "No messages yet"
    val sticker = message.sticker
    val file = message.file
    val said = when {
        message.deleted -> "Message deleted"
        message.text != null -> message.text
        sticker != null -> sticker.words?.let { "Sticker: $it" } ?: "Sticker"
        file != null -> "📎 ${file.name}"
        else -> "Written before this device joined"
    }
    return if (message.mine) "You: $said" else said.orEmpty()
}

private fun about(chat: ChatInfo): String {
    val group = chat.group
    val lastOnline = chat.lastOnline
    return when {
        group != null -> {
            val joined = group.members.filter { it.accepted }
            if (joined.size <= 1) "Nobody else has joined yet" else joined.joinToString { if (it.isMe) "you" else it.name }
        }
        chat.blocked -> "Blocked"
        chat.online -> "Online"
        lastOnline != null -> "Last online ${day(lastOnline)}, ${clock(lastOnline)}"
        else -> "Friend"
    }
}

/** The time today, the day before that. */
private fun lastTime(unix: Long) = dayName(unix).let { if (it == "Today") clock(unix) else if (it == "Yesterday") it else DateFormat.getDateInstance(DateFormat.SHORT).format(Date(unix * 1000)) }

/** How many messages wait, in a red pill; nothing for none. */
@Composable
fun Unread(count: UInt, modifier: Modifier = Modifier) {
    if (count == 0u) return
    Text(
        if (count > 99u) "99+" else count.toString(),
        color = Color.White,
        style = MaterialTheme.typography.labelSmall,
        modifier = modifier
            .clip(RoundedCornerShape(50))
            .background(Color(0xFFC62647))
            .padding(horizontal = 7.dp, vertical = 2.dp)
            .semantics { contentDescription = "$count unread" },
    )
}

/** Chats with friends and in groups. [open] is the key of the one on the screen. */
@Composable
fun ChatsScreen(open: String?, onSignIn: () -> Unit, onOpen: (String?) -> Unit) {
    val context = LocalContext.current
    val vm: ChatsViewModel = viewModel(key = "chats")
    val chats by Chats.list.collectAsState()
    LaunchedEffect(Unit) {
        runCatching { Chats.refresh(context) }.onFailure { vm.state.show(it.userMessage(), error = true) }
    }
    val chat = chats?.chats?.firstOrNull { it.key == open }
    if (chat != null) {
        BackHandler { onOpen(null) }
        Room(vm, chat, onBack = { onOpen(null) })
    } else {
        ChatListPane(vm, onSignIn, onOpen)
    }
}

/** Chats kept at the top of the list, on this phone only. */
private class Favourites(context: android.content.Context) {
    private val preferences = context.getSharedPreferences("sharely", android.content.Context.MODE_PRIVATE)
    var keys by mutableStateOf(preferences.getStringSet("favourite_chats", null).orEmpty().toSet())
        private set

    fun toggle(key: String) {
        keys = if (key in keys) keys - key else keys + key
        preferences.edit().putStringSet("favourite_chats", keys).apply()
    }
}

/** Asks once, when there is something to be told about; later it is under Settings. */
@Composable
private fun AskForNotices() {
    val context = LocalContext.current
    val ask = rememberLauncherForActivityResult(androidx.activity.result.contract.ActivityResultContracts.RequestPermission()) {}
    LaunchedEffect(Unit) {
        if (android.os.Build.VERSION.SDK_INT < 33) return@LaunchedEffect
        val permission = android.Manifest.permission.POST_NOTIFICATIONS
        val preferences = context.getSharedPreferences("sharely", android.content.Context.MODE_PRIVATE)
        val granted = context.checkSelfPermission(permission) == android.content.pm.PackageManager.PERMISSION_GRANTED
        if (granted || preferences.getBoolean("asked_for_notices", false)) return@LaunchedEffect
        preferences.edit().putBoolean("asked_for_notices", true).apply()
        ask.launch(permission)
    }
}

@Composable
private fun ChatListPane(vm: ChatsViewModel, onSignIn: () -> Unit, onOpen: (String) -> Unit) {
    var search by remember { mutableStateOf("") }
    val chats by Chats.list.collectAsState()
    var dialog by remember { mutableStateOf("") }
    val known = chats
    val context = LocalContext.current
    val favourites = remember { Favourites(context) }
    var only by remember { mutableStateOf(0) }
    if (known != null) AskForNotices()
    Column(Modifier.fillMaxSize()) {
        TopLine("Chats") {
            if (known != null) {
                Pill("New group", Icons.Add) { dialog = "new" }
                IconAction(Icons.Settings, "Chat settings", { dialog = "settings" })
            }
        }
        Page {
            if (known == null) {
                InfoCard {
                    Hint("Sign in to chat with friends and share files with them.")
                    WideButton("Sign in or create an account", onClick = onSignIn)
                }
                return@Page
            }
            if (known.chats.size > 4 || search.isNotEmpty()) {
                OutlinedTextField(
                    search, { search = it },
                    placeholder = { Text("Search") },
                    leadingIcon = { Drawing(Icons.Search) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            if (known.chats.isEmpty()) Hint("No chats yet. Add a friend under People, or start a group.")
            if (known.chats.isNotEmpty()) Segments(listOf("All", "Unread", "Groups"), only) { only = it }
            val shown = known.chats
                .filter { it.name.contains(search.trim(), ignoreCase = true) }
                .filter { only == 0 || (if (only == 1) it.unread > 0u else it.group != null) }
                .sortedByDescending { it.key in favourites.keys }
            if (shown.isEmpty() && known.chats.isNotEmpty()) {
                Hint(if (search.isNotBlank()) "No chat with that name here." else if (only == 1) "Everything is read." else "No groups yet.")
            }
            RowsCard(shown) { chat ->
                val favourite = chat.key in favourites.keys
                CardRow(
                    if (favourite) "♥ ${chat.name}" else chat.name, inWords(chat.last), { onOpen(chat.key) },
                    onHold = {
                        favourites.toggle(chat.key)
                        vm.state.show(if (favourite) "${chat.name} is no favourite any more." else "${chat.name} stays at the top now.")
                    },
                    start = { Face(chat.avatar, chat.name, 50.dp, online = chat.online) },
                ) {
                    Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        chat.last?.let { Text(lastTime(it.atUnix), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            if (chat.muted) Text("🔕", Modifier.semantics { contentDescription = "Muted" }, style = MaterialTheme.typography.labelMedium)
                            Unread(chat.unread)
                        }
                    }
                }
            }
            if (known.chats.isNotEmpty()) Hint("Hold a chat to keep it at the top.")
            Pill("Find a public group", Icons.Search, strong = false) { dialog = "find" }
            StatusLine(vm.state)
        }
    }
    when (dialog) {
        "new" -> NewGroupDialog(vm, onOpen) { dialog = "" }
        "find" -> FindGroupDialog(vm, onOpen) { dialog = "" }
        "settings" -> ChatSettingsDialog(vm) { dialog = "" }
    }
}

@Composable
private fun Room(vm: ChatsViewModel, chat: ChatInfo, onBack: () -> Unit) {
    val context = LocalContext.current
    val changes by Chats.changes.collectAsState()
    val key = chat.key
    val (messages, more) = vm.pages[key] ?: (emptyList<ChatMessage>() to false)
    var menu by remember(key) { mutableStateOf<ChatMessage?>(null) }
    var tray by remember(key) { mutableStateOf(false) }
    /** Looked at once more before it goes. */
    var picked by remember(key) { mutableStateOf<Uri?>(null) }
    ChatLook.load(context)

    DisposableEffect(key) {
        Chats.open = key
        Chats.read(context, key)
        onDispose { Chats.open = null }
    }
    LaunchedEffect(key, changes) {
        try {
            val client = Sharely.get(context).client
            val newest = io { client.chatMessages(key, null) }
            // Older ones that were loaded stay if nothing is missing between the two.
            val shown = vm.pages[key]?.first.orEmpty()
            val first = newest.messages.firstOrNull()?.id ?: Long.MAX_VALUE
            val older = if (newest.more && shown.any { it.id >= first }) shown.filter { it.id < first } else emptyList()
            vm.pages[key] = (older + newest.messages) to (if (older.isEmpty()) newest.more else vm.pages[key]?.second ?: false)
            val last = newest.messages.lastOrNull()
            if (chat.unread > 0u && last != null && IncomingFiles.appVisible) io { client.markChatRead(key, last.id) }
        } catch (error: Exception) {
            if (error is kotlinx.coroutines.CancellationException) throw error
            vm.state.show(error.userMessage(), error = true)
        }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        picked = uri
    }
    fun send(uri: Uri) = vm.send(context, key, context.displayName(uri)) {
        io {
            val source = context.copyToCache(uri)
            try {
                Sharely.get(context).client.sendChatFile(key, source.absolutePath, CHUNK_SIZE)
            } finally {
                source.parentFile?.deleteRecursively()
            }
        }
    }
    fun send(sticker: StickerPicture) = vm.send(context, key, "the sticker") {
        io { Sharely.get(context).client.sendChatSticker(key, sticker) }
    }
    picked?.let { uri ->
        val file = remember(uri) { context.pickedFile(uri) }
        FormDialog("Send to ${chat.name}?", yes = "Send", onDismiss = { picked = null }, onYes = {
            picked = null
            send(uri)
        }) {
            FilePicture(file, 200.dp)
            Text(file.name, fontWeight = FontWeight.Bold)
            Text(formatBytes(file.size.toULong()), style = MaterialTheme.typography.bodySmall)
        }
    }

    Column(Modifier.fillMaxSize().padding(horizontal = 12.dp, vertical = 4.dp)) {
        RoomHeader(vm, chat, onBack)
        // Newest at the bottom, and it stays in view as more come.
        LazyColumn(
            Modifier.weight(1f).fillMaxWidth().then(ChatLook.background?.let { Modifier.clip(RoundedCornerShape(22.dp)).background(it) } ?: Modifier),
            contentPadding = PaddingValues(if (ChatLook.background == null) 0.dp else 10.dp),
            reverseLayout = true,
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            val newestFirst = messages.asReversed()
            items(newestFirst.size, key = { newestFirst[it].id }) { at ->
                val message = newestFirst[at]
                val before = newestFirst.getOrNull(at + 1)
                Column(Modifier.fillMaxWidth()) {
                    if (before == null || day(before.atUnix) != day(message.atUnix)) {
                        Text(
                            day(message.atUnix),
                            style = MaterialTheme.typography.labelMedium,
                            modifier = Modifier.align(Alignment.CenterHorizontally).padding(8.dp),
                        )
                    }
                    Bubble(
                        chat, message,
                        withName = chat.group != null && !message.mine && before?.sender != message.sender,
                        onMenu = { menu = message },
                        onSave = { file, share ->
                            vm.act(context, "Receiving $file…") {
                                val client = Sharely.get(context).client
                                io { Chats.receive(context, share) { directory -> client.receiveChatFile(message.sender, share, directory, null) } }
                                "Saved $file."
                            }
                        },
                        onDecline = { file, share ->
                            vm.act(context, "Declining $file…") {
                                io { Sharely.get(context).client.dismissMailboxShare(share) }
                                "$file is not taken on this phone."
                            }
                        },
                    )
                }
            }
            if (messages.isEmpty()) item { Text("Say hello to ${chat.name}.", Modifier.padding(24.dp)) }
            if (more) item {
                TextButton(enabled = !vm.state.busy, onClick = {
                    vm.act(context, "Loading…") {
                        val older = io { Sharely.get(context).client.chatMessages(key, messages.first().id) }
                        vm.pages[key] = (older.messages + messages) to older.more
                        null
                    }
                }) { Text("Show older messages") }
            }
        }
        StatusLine(vm.state)
        vm.notSent.filter { it.chat == key }.forEach { one ->
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("Not sent: ${one.what}. ${one.why}", Modifier.weight(1f), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                TextButton(enabled = !vm.state.busy, onClick = one.again) { Text("Try again") }
                IconAction(Icons.Close, "Forget it", { vm.notSent.remove(one) })
            }
        }
        if (chat.canWrite) {
            Row(
                Modifier.fillMaxWidth().padding(vertical = 6.dp),
                verticalAlignment = Alignment.Bottom,
                horizontalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                IconAction(Icons.Clip, "Send a file", { picker.launch(arrayOf("*/*")) }, enabled = !vm.state.busy)
                IconAction(Icons.Smile, "Stickers and emoji", { tray = true })
                OutlinedTextField(
                    value = vm.drafts[key].orEmpty(),
                    onValueChange = { vm.drafts[key] = it },
                    placeholder = { Text("Message") },
                    maxLines = 5,
                    shape = RoundedCornerShape(24.dp),
                    modifier = Modifier.weight(1f),
                )
                IconAction(Icons.Send, "Send", enabled = !vm.state.busy && vm.drafts[key].orEmpty().isNotBlank(), onClick = {
                    val text = vm.drafts[key].orEmpty()
                    vm.act(context, "Sending…") {
                        io { Sharely.get(context).client.sendChatText(key, text) }
                        // What was typed stays if it did not go.
                        if (vm.drafts[key] == text) vm.drafts.remove(key)
                        null
                    }
                })
            }
        } else {
            Text(
                if (chat.blocked) "You blocked them. Unblock them in the menu to write." else "Only the admin can write in this group.",
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.align(Alignment.CenterHorizontally).padding(12.dp),
            )
        }
    }
    menu?.let { MessageDialog(vm, chat, it) { menu = null } }
    if (tray) {
        StickerSheet(
            onEmoji = { vm.drafts[key] = vm.drafts[key].orEmpty() + it },
            onSticker = {
                tray = false
                send(it)
            },
            onDismiss = { tray = false },
        )
    }
}

@Composable
private fun RoomHeader(vm: ChatsViewModel, chat: ChatInfo, onBack: () -> Unit) {
    val context = LocalContext.current
    val group = chat.group
    var menu by remember { mutableStateOf(false) }
    var dialog by remember(chat.key) { mutableStateOf("") }
    var sure by remember(chat.key) { mutableStateOf<Sure?>(null) }
    fun client() = Sharely.get(context).client

    Row(
        Modifier.fillMaxWidth().card().padding(8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        IconAction(Icons.Back, "Back to chats", onBack)
        Face(chat.avatar, chat.name, online = chat.online)
        Column(Modifier.weight(1f)) {
            Text(chat.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(about(chat), style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Box {
            IconAction(Icons.More, "Chat menu", { menu = true })
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                @Composable
                fun choice(label: String, action: () -> Unit) = DropdownMenuItem(text = { Text(label) }, onClick = {
                    menu = false
                    action()
                })
                if (group != null) choice("Group members") { dialog = "group" }
                choice(if (chat.muted) "Unmute notifications" else "Mute notifications") {
                    vm.act(context, "Saving…") {
                        io {
                            val settings = client().chatSettings()
                            val muted = settings.muted - chat.key
                            client().setChatSettings(settings.copy(muted = if (chat.muted) muted else muted + chat.key))
                        }
                        null
                    }
                }
                choice("Chat settings") { dialog = "settings" }
                choice("Clear chat") {
                    sure = Sure("Clear this chat?", "It is emptied for you only.", "Clear") { client().clearChat(chat.key) }
                }
                if (group == null) {
                    if (chat.blocked) {
                        choice("Unblock") {
                            vm.act(context, "Unblocking…") {
                                io { client().setBlocked(chat.key, false) }
                                null
                            }
                        }
                    } else {
                        choice("Block") {
                            sure = Sure(
                                "Block ${chat.name}?",
                                "Neither of you can send to the other or see when the other is online until you unblock them.",
                                "Block",
                            ) { client().setBlocked(chat.key, true) }
                        }
                    }
                    choice("Remove friend") {
                        sure = Sure("Remove ${chat.name}?", "The chat goes for both of you.", "Remove") { client().removePerson(chat.key) }
                    }
                } else if (group.isAdmin) {
                    choice("Delete group") {
                        sure = Sure("Delete ${group.name}?", "The group and its chat go for everyone.", "Delete") { client().deleteSharedGroup(group.groupId) }
                    }
                } else {
                    choice("Leave group") {
                        sure = Sure("Leave ${group.name}?", "You no longer get what is sent in it.", "Leave") { client().leaveGroup(group.groupId, null) }
                    }
                }
            }
        }
    }
    sure?.let { asked ->
        ConfirmDialog(asked.title, asked.text, asked.confirm, onConfirm = {
            vm.act(context, "Working…") {
                io { asked.action() }
                vm.pages.remove(chat.key)
                null
            }
        }, onDismiss = { sure = null })
    }
    if (dialog == "settings") ChatSettingsDialog(vm) { dialog = "" }
    if (dialog == "group" && group != null) GroupDialog(vm, group) { dialog = "" }
}

/** Something to be held to, since it cannot be undone. */
private class Sure(val title: String, val text: String, val confirm: String, val action: () -> Unit)

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Bubble(chat: ChatInfo, message: ChatMessage, withName: Boolean, onMenu: () -> Unit, onSave: (String, ByteArray) -> Unit, onDecline: (String, ByteArray) -> Unit) {
    val context = LocalContext.current
    val loose = message.sticker != null && !message.deleted
    val seen = message.id <= chat.seen
    val ink = if (message.mine && !loose) Color.White else MaterialTheme.colorScheme.onSurface
    val back = when {
        loose -> Color.Transparent
        message.mine -> Color(0xFF3B52EE)
        else -> MaterialTheme.colorScheme.surfaceContainer
    }
    val shape = RoundedCornerShape(18.dp, 18.dp, if (message.mine) 6.dp else 18.dp, if (message.mine) 18.dp else 6.dp)
    Column(Modifier.fillMaxWidth(), horizontalAlignment = if (message.mine) Alignment.End else Alignment.Start) {
        Column(
            Modifier
                .widthIn(max = 300.dp)
                .clip(shape)
                .background(back)
                .combinedClickable(
                    enabled = !message.deleted,
                    onLongClickLabel = "React, edit or delete",
                    onLongClick = onMenu,
                    onClick = onMenu,
                )
                .padding(horizontal = 13.dp, vertical = 8.dp),
        ) {
            if (withName) {
                Text(message.senderName, color = MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold)
            }
            val text = message.text
            val sticker = message.sticker
            val file = message.file
            when {
                message.deleted -> Text("Message deleted", color = ink, fontStyle = FontStyle.Italic)
                text != null -> Text(text, color = ink, style = MaterialTheme.typography.bodyLarge.let { it.copy(fontSize = it.fontSize * ChatLook.scale, lineHeight = it.lineHeight * ChatLook.scale) })
                sticker != null -> {
                    val image = remember(message.messageId) { stickerImage(sticker) }
                    if (image == null) Text("A sticker from a newer Sharely. Update Sharely to see it.", color = ink)
                    else Image(image, contentDescription = "Sticker" + sticker.words?.let { ": $it" }.orEmpty(), modifier = Modifier.size(150.dp))
                }
                file != null -> {
                    Text(file.name, color = ink)
                    Text(formatBytes(file.sizeBytes), color = ink, style = MaterialTheme.typography.bodySmall)
                    val path = file.savedPath
                    val share = file.waitingShare
                    if (path != null && File(path).exists()) {
                        TextButton(onClick = {
                            runCatching { context.viewFile(ReceivedFile(File(path), mediaTypeOf(file.name), file.name)) }
                                .onFailure { context.toast("No app on this phone opens this file. It is in Downloads, in the folder Sharely.") }
                        }) { Text("Open", color = ink) }
                    } else if (share != null) {
                        Row {
                            TextButton(onClick = { onSave(file.name, share) }) { Text("Save", color = ink) }
                            TextButton(onClick = { onDecline(file.name, share) }) { Text("Decline", color = ink) }
                        }
                    }
                }
                else -> Text("Written before this device joined the account.", color = ink, fontStyle = FontStyle.Italic)
            }
            Row(Modifier.align(Alignment.End)) {
                Text(
                    (if (message.edited) "Edited · " else "") + clock(message.atUnix),
                    color = ink,
                    style = MaterialTheme.typography.labelSmall,
                )
                if (message.mine && !message.deleted) {
                    Text(
                        if (seen) " ✓✓" else " ✓",
                        color = if (!seen) ink else if (loose) MaterialTheme.colorScheme.primary else Color(0xFF9FE8FF),
                        style = MaterialTheme.typography.labelSmall,
                        modifier = Modifier.semantics { contentDescription = if (seen) "Seen" else "Sent" },
                    )
                }
            }
        }
        if (message.reactions.isNotEmpty()) {
            Text(
                message.reactions.groupingBy { it.emoji }.eachCount().entries.joinToString(" ") { (emoji, count) -> if (count > 1) "$emoji $count" else emoji },
                modifier = Modifier
                    .clip(RoundedCornerShape(50))
                    .background(MaterialTheme.colorScheme.surfaceContainerHigh)
                    .clickable(onClick = onMenu)
                    .padding(horizontal = 8.dp, vertical = 2.dp),
            )
        }
    }
}
