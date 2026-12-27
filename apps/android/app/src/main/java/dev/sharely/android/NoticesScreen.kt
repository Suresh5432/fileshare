package dev.sharely.android

import android.content.Context
import android.text.format.DateUtils
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.EarlierNotice
import uniffi.sharely_ffi.Notice
import uniffi.sharely_ffi.NoticeChoices
import uniffi.sharely_ffi.NoticeKind

/** The list behind the bell. */
object Bell {
    private val unseen = MutableStateFlow(0)
    val count: StateFlow<Int> = unseen

    /** Blocks. */
    fun look(context: Context) {
        runCatching { Sharely.get(context).client.earlierNotices().count { !it.seen } }.onSuccess { unseen.value = it }
    }

    /** List that a file came. Blocks. Returns whether the user wants to be told. */
    fun fileCame(context: Context, title: String, text: String): Boolean {
        val notice = Notice(NoticeKind.FILE, null, title, text)
        val wanted = runCatching { Sharely.get(context).client.note(notice) }.getOrDefault(false)
        look(context)
        return wanted
    }
}

@Composable
fun BellButton(onClick: () -> Unit) {
    val context = LocalContext.current
    val count by Bell.count.collectAsState()
    val changes by Chats.changes.collectAsState()
    LaunchedEffect(changes) { io { Bell.look(context) } }
    Box(contentAlignment = Alignment.TopEnd) {
        IconAction(Icons.Bell, if (count == 0) "Notifications" else "Notifications, $count new", onClick)
        Unread(count.toUInt(), Modifier.offset(x = (-4).dp, y = 4.dp))
    }
}

/** What happened lately. A tap leads to where it was. */
@Composable
fun NoticesScreen(sharely: Sharely, onBack: () -> Unit, onSettings: () -> Unit, onOpen: (EarlierNotice) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val changes by Chats.changes.collectAsState()
    var notices by remember { mutableStateOf<List<EarlierNotice>?>(null) }
    LaunchedEffect(changes) {
        runCatching {
            io {
                // As they were before this visit, so that the new ones stand out.
                sharely.client.earlierNotices().also {
                    sharely.client.seeNotices()
                    Bell.look(context)
                }
            }
        }.onSuccess { now -> notices = now.map { one -> one.copy(seen = one.seen && notices?.any { !it.seen && it.at == one.at && it.text == one.text } != true) } }
    }
    Column(Modifier.fillMaxSize()) {
        TopLine("Notifications", onBack) { IconAction(Icons.Settings, "Notification settings", onSettings) }
        Page {
            val all = notices
            if (all.isNullOrEmpty()) {
                Box(Modifier.fillMaxWidth().card().padding(vertical = 26.dp)) {
                    Hint(if (all == null) "…" else "Messages, files and friend requests are listed here.")
                }
                return@Page
            }
            Heading("Lately", "Clear") {
                scope.launch {
                    runCatching { io { sharely.client.clearNotices(); Bell.look(context) } }.onSuccess { notices = emptyList() }
                }
            }
            RowsCard(all) { one ->
                val ago = DateUtils.getRelativeTimeSpanString(one.at.toLong() * 1000, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS)
                CardRow(
                    one.title, "${one.text} · $ago", { onOpen(one) },
                    start = {
                        when (one.kind) {
                            NoticeKind.MESSAGE -> Badge(Icons.Chat, Tint.blue, MaterialTheme.shapes.extraSmall, tint = Tint.blueInk)
                            NoticeKind.FILE -> Badge(Icons.Receive, Tint.green, MaterialTheme.shapes.extraSmall, tint = Tint.greenInk)
                            NoticeKind.PEOPLE -> Badge(Icons.People, Tint.violet, MaterialTheme.shapes.extraSmall, tint = Tint.violetInk)
                        }
                    },
                ) { if (!one.seen) Unread(1u, Modifier) }
            }
        }
    }
}

/** What may interrupt the user. */
@Composable
fun NoticeSwitches(sharely: Sharely) {
    val scope = rememberCoroutineScope()
    var choices by remember { mutableStateOf<NoticeChoices?>(null) }
    LaunchedEffect(Unit) { runCatching { io { sharely.client.noticeChoices() } }.onSuccess { choices = it } }
    val now = choices ?: return
    fun change(to: NoticeChoices) {
        choices = to
        scope.launch { runCatching { io { sharely.client.setNoticeChoices(to) } }.onFailure { choices = now } }
    }
    InfoCard {
        Text("Notify me of", style = MaterialTheme.typography.titleSmall)
        CardRow("Messages", start = {}) { Switch(now.messages, { change(now.copy(messages = it)) }) }
        CardRow("Files", "That come, or wait for you", start = {}) { Switch(now.files, { change(now.copy(files = it)) }) }
        CardRow("Friend requests and groups", start = {}) { Switch(now.people, { change(now.copy(people = it)) }) }
        Text("What you switch off is still listed under the bell.", style = MaterialTheme.typography.bodySmall)
    }
}
