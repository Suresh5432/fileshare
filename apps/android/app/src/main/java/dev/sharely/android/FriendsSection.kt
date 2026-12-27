package dev.sharely.android

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.provider.ContactsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.viewmodel.compose.viewModel
import org.json.JSONArray
import org.json.JSONObject
import uniffi.sharely_ffi.FoundPerson
import uniffi.sharely_ffi.PersonState
import uniffi.sharely_ffi.SharedGroup
import uniffi.sharely_ffi.SharelyClient

/** At most as many as the server looks for at once. */
private const val MOST_CONTACTS = 1000

private fun Context.mayReadContacts() =
    ContextCompat.checkSelfPermission(this, Manifest.permission.READ_CONTACTS) == PackageManager.PERMISSION_GRANTED

/** The email addresses in the phone's address book. Blocks. */
private fun Context.contactEmails(): List<String> {
    val emails = LinkedHashSet<String>()
    val email = ContactsContract.CommonDataKinds.Email.ADDRESS
    contentResolver.query(ContactsContract.CommonDataKinds.Email.CONTENT_URI, arrayOf(email), null, null, null)?.use { rows ->
        while (rows.moveToNext() && emails.size < MOST_CONTACTS) {
            rows.getString(0)?.trim()?.lowercase()?.takeIf { '@' in it }?.let(emails::add)
        }
    }
    return emails.toList()
}

/**
 * Contacts who use Sharely. The server is asked at most once a day, since it allows only so
 * many lookups; in between, what it said last. Blocks.
 */
private fun Context.friendsAmongContacts(client: SharelyClient): List<FoundPerson> {
    val preferences = getSharedPreferences("sharely", Context.MODE_PRIVATE)
    val account = client.ownAccount()?.userId?.toHex() ?: return emptyList()
    val now = System.currentTimeMillis()
    val saved = runCatching { JSONObject(preferences.getString("contacts_found", null).orEmpty()) }.getOrNull()
    if (saved != null && saved.optString("account") == account && now - saved.optLong("at") in 0 until 86_400_000L) {
        val people = saved.getJSONArray("people")
        return List(people.length()) { index ->
            val one = people.getJSONObject(index)
            FoundPerson(
                contact = one.getString("contact"),
                userId = one.getString("user"),
                username = one.getString("name"),
                avatar = if (one.has("avatar")) one.getInt("avatar").toUShort() else null,
            )
        }
    }
    val emails = contactEmails()
    val found = if (emails.isEmpty()) emptyList() else client.findPeople(emails)
    val people = JSONArray()
    found.forEach { one ->
        val item = JSONObject().put("contact", one.contact).put("user", one.userId).put("name", one.username)
        one.avatar?.let { item.put("avatar", it.toInt()) }
        people.put(item)
    }
    val text = JSONObject().put("account", account).put("at", now).put("people", people).toString()
    preferences.edit().putString("contacts_found", text).apply()
    return found
}

@Composable
private fun PersonRow(avatar: UShort?, name: String, detail: String?, buttons: @Composable () -> Unit) {
    Column {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Face(avatar, name)
            Column(Modifier.weight(1f)) {
                Text(name, style = MaterialTheme.typography.titleSmall)
                detail?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
            }
        }
        Row { buttons() }
    }
}

/** Friends, requests, groups and who is blocked: the top of the People tab. */
@Composable
fun FriendsSection(onOpenChat: (String) -> Unit) {
    val context = LocalContext.current
    val vm: ChatsViewModel = viewModel(key = "chats")
    val state = vm.state
    val known by Chats.list.collectAsState()
    var name by remember { mutableStateOf("") }
    var removing by remember { mutableStateOf<Pair<String, String>?>(null) }
    var members by remember { mutableStateOf<SharedGroup?>(null) }
    var dialog by remember { mutableStateOf("") }
    var found by remember { mutableStateOf<List<FoundPerson>?>(null) }
    var mayRead by remember { mutableStateOf(context.mayReadContacts()) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { mayRead = it }

    LaunchedEffect(Unit) { runCatching { Chats.refresh(context) } }
    val chats = known
    if (chats == null) {
        SectionTitle("Friends")
        Text("To add friends and chat with them, sign in or create an account on the Account tab.")
        return
    }
    val client = Sharely.get(context).client
    // Once allowed, contacts who join later are found without asking again.
    LaunchedEffect(mayRead) {
        if (mayRead) found = runCatching { io { context.friendsAmongContacts(client) } }.getOrDefault(emptyList())
    }
    fun act(working: String, said: String? = null, block: () -> Unit) = vm.act(context, working) {
        io(block)
        said
    }

    val people = chats.people
    val asks = people.people.filter { it.state == PersonState.ASKS }
    val invited = people.groups.filter { !it.accepted }
    if (asks.isNotEmpty() || invited.isNotEmpty()) {
        SectionTitle("Waiting for your answer")
        InfoCard {
            asks.forEach { one ->
                PersonRow(one.avatar, one.name, "Wants to be your friend") {
                    TextButton(enabled = !state.busy, onClick = { act("Accepting…", "${one.name} is your friend now.") { client.acceptPerson(one.userId) } }) { Text("Accept") }
                    TextButton(enabled = !state.busy, onClick = { act("Declining…") { client.removePerson(one.userId) } }) { Text("Decline") }
                }
            }
            invited.forEach { group ->
                PersonRow(null, group.name, "Invites you to this group") {
                    TextButton(enabled = !state.busy, onClick = { act("Joining…", "You joined ${group.name}.") { client.joinGroup(group.groupId) } }) { Text("Join") }
                    TextButton(enabled = !state.busy, onClick = { act("Declining…") { client.leaveGroup(group.groupId, null) } }) { Text("Decline") }
                }
            }
        }
    }

    SectionTitle("Friends")
    InfoCard {
        people.people.filter { it.state == PersonState.FRIEND }.forEach { one ->
            PersonRow(one.avatar, one.name, if (one.blocked) "Blocked" else "Friend") {
                TextButton(onClick = { onOpenChat(one.userId) }) { Text("Chat") }
                TextButton(enabled = !state.busy, onClick = { removing = one.userId to one.name }) { Text("Remove") }
            }
        }
        people.people.filter { it.state == PersonState.ASKED }.forEach { one ->
            PersonRow(one.avatar, one.name, "Has not answered yet") {
                TextButton(enabled = !state.busy, onClick = { act("Taking it back…") { client.removePerson(one.userId) } }) { Text("Take back") }
            }
        }
        OutlinedTextField(
            value = name,
            onValueChange = { name = it },
            label = { Text("Username or email address") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        WideButton("Add friend", enabled = !state.busy && name.isNotBlank(), state = state) {
            vm.act(context, "Asking…") {
                val answer = io { client.askPerson(name.trim()) }
                name = ""
                if (answer == PersonState.FRIEND) "You are friends now." else "Request sent. You can send to each other once they accept."
            }
        }
        CheckRow("Let others find me by my email address", people.findable) { on -> act("Saving…") { client.setFindable(on) } }
    }

    SectionTitle("Friends from your contacts")
    InfoCard {
        val known = people.people.map { it.userId }.toSet()
        val news = found?.filter { it.userId !in known }
        if (!mayRead) {
            Text(
                "Sharely can look which of your contacts use it. It sends the email addresses in your contacts to " +
                    "your Sharely server, which compares them and does not keep them. While you allow it, it looks again once a day when you open this tab.",
            )
            WideButton("Find friends from contacts") { permission.launch(Manifest.permission.READ_CONTACTS) }
        } else if (news.isNullOrEmpty()) {
            Text(if (found == null) "Looking through your contacts…" else "None of your other contacts use Sharely yet.")
        } else {
            news.forEach { one ->
                PersonRow(one.avatar, one.username, one.contact) {
                    TextButton(enabled = !state.busy, onClick = { act("Asking…", "Request sent.") { client.askPerson(one.username) } }) { Text("Add friend") }
                }
            }
        }
    }

    SectionTitle("Groups")
    InfoCard {
        people.groups.filter { it.accepted }.forEach { group ->
            val joined = group.members.count { it.accepted }
            PersonRow(
                null, group.name,
                "$joined joined" + (if (group.public) " · Public" else "") + if (group.isAdmin) " · You are the admin" else "",
            ) {
                TextButton(onClick = { onOpenChat("group:${group.groupId}") }) { Text("Chat") }
                TextButton(onClick = { members = group }) { Text("Members") }
            }
        }
        Row {
            TextButton(onClick = { dialog = "new" }) { Text("New group") }
            TextButton(onClick = { dialog = "find" }) { Text("Find a group") }
        }
    }

    if (people.blocked.isNotEmpty()) {
        SectionTitle("Blocked")
        InfoCard {
            people.blocked.forEach { one ->
                PersonRow(one.avatar, one.name, null) {
                    TextButton(enabled = !state.busy, onClick = { act("Unblocking…") { client.setBlocked(one.userId, false) } }) { Text("Unblock") }
                }
            }
        }
    }
    StatusLine(state)

    removing?.let { (user, who) ->
        ConfirmDialog(
            title = "Remove $who?",
            text = "You can no longer send each other files or messages, and the chat goes for both.",
            confirm = "Remove",
            onConfirm = { act("Removing…", "Removed $who.") { client.removePerson(user) } },
            onDismiss = { removing = null },
        )
    }
    members?.let { GroupDialog(vm, it) { members = null } }
    when (dialog) {
        "new" -> NewGroupDialog(vm, onOpenChat) { dialog = "" }
        "find" -> FindGroupDialog(vm, onOpenChat) { dialog = "" }
    }
}
