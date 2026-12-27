package dev.sharely.android

import androidx.compose.foundation.layout.RowScope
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
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlinx.coroutines.launch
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

/** Someone in the phone's address book, with one way to write to them. */
private class Contact(val name: String, val emails: MutableList<String> = mutableListOf(), var phone: String? = null)

/** The whole address book. Blocks. */
private fun Context.addressBook(): List<Contact> {
    val people = LinkedHashMap<Long, Contact>()
    val id = ContactsContract.Data.CONTACT_ID
    val name = ContactsContract.Data.DISPLAY_NAME_PRIMARY
    fun read(uri: android.net.Uri, column: String, use: (Contact, String) -> Unit) =
        contentResolver.query(uri, arrayOf(id, name, column), null, null, name)?.use { rows ->
            while (rows.moveToNext()) {
                val value = rows.getString(2)?.trim().orEmpty()
                val called = rows.getString(1)?.trim().orEmpty()
                if (value.isNotEmpty() && called.isNotEmpty()) use(people.getOrPut(rows.getLong(0)) { Contact(called) }, value)
            }
        }
    read(ContactsContract.CommonDataKinds.Email.CONTENT_URI, ContactsContract.CommonDataKinds.Email.ADDRESS) { one, email -> one.emails += email.lowercase() }
    read(ContactsContract.CommonDataKinds.Phone.CONTENT_URI, ContactsContract.CommonDataKinds.Phone.NUMBER) { one, phone -> if (one.phone == null) one.phone = phone }
    return people.values.toList()
}

/** Open the phone's mail or messages with an invitation, which the user sends or not. */
private fun Context.invite(one: Contact, site: String, me: String?) {
    val text = "Join me on Sharely to chat and share files, end-to-end encrypted: $site" + me?.let { " My username is $it." }.orEmpty()
    val email = one.emails.firstOrNull()
    val intent = if (email != null) {
        android.content.Intent(android.content.Intent.ACTION_SENDTO, android.net.Uri.fromParts("mailto", email, null))
            .putExtra(android.content.Intent.EXTRA_SUBJECT, "Join me on Sharely")
            .putExtra(android.content.Intent.EXTRA_TEXT, text)
    } else {
        android.content.Intent(android.content.Intent.ACTION_SENDTO, android.net.Uri.fromParts("smsto", one.phone, null)).putExtra("sms_body", text)
    }
    runCatching { startActivity(intent) }.onFailure { shareText(text) }
}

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
private fun PersonRow(avatar: UShort?, name: String, detail: String?, onClick: (() -> Unit)? = null, buttons: @Composable RowScope.() -> Unit) =
    CardRow(name, detail, onClick, start = { Face(avatar, name, 44.dp) }) { buttons() }

/** Friends, requests, groups and who is blocked: the top of the People tab. */
@Composable
fun FriendsSection(onOpenChat: (String) -> Unit, onSignIn: () -> Unit) {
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
        InfoCard {
            Hint("Sign in to add friends, chat with them and send to them anywhere.")
            WideButton("Sign in or create an account", onClick = onSignIn)
        }
        return
    }
    val client = Sharely.get(context).client
    // Once allowed, contacts who join later are found without asking again.
    var book by remember { mutableStateOf<List<Contact>>(emptyList()) }
    var search by remember { mutableStateOf("") }
    LaunchedEffect(mayRead) {
        if (mayRead) book = runCatching { io { context.addressBook() } }.getOrDefault(emptyList())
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
        Heading("Waiting for your answer")
        RowsCard(asks) { one ->
            PersonRow(one.avatar, one.name, "Wants to be your friend") {
                Pill("Accept", enabled = !state.busy) { act("Accepting…", "${one.name} is your friend now.") { client.acceptPerson(one.userId) } }
                IconAction(Icons.Close, "Decline ${one.name}", { act("Declining…") { client.removePerson(one.userId) } }, enabled = !state.busy)
            }
        }
        RowsCard(invited) { group ->
            PersonRow(null, group.name, "Invites you to this group") {
                Pill("Join", enabled = !state.busy) { act("Joining…", "You joined ${group.name}.") { client.joinGroup(group.groupId) } }
                IconAction(Icons.Close, "Decline ${group.name}", { act("Declining…") { client.leaveGroup(group.groupId, null) } }, enabled = !state.busy)
            }
        }
    }

    InfoCard {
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
    }
    StatusLine(state)

    val friends = people.people.filter { it.state == PersonState.FRIEND }
    val asked = people.people.filter { it.state == PersonState.ASKED }
    Heading("Friends")
    if (friends.isEmpty() && asked.isEmpty()) Hint("No friends yet. Add one above.")
    RowsCard(friends + asked) { one ->
        if (one.state == PersonState.ASKED) {
            PersonRow(one.avatar, one.name, "Has not answered yet") {
                Pill("Take back", strong = false, enabled = !state.busy) { act("Taking it back…") { client.removePerson(one.userId) } }
            }
        } else {
            val online = chats.chats.any { it.key == one.userId && it.online }
            PersonRow(one.avatar, one.name, if (one.blocked) "Blocked" else if (online) "Online" else "Friend", { onOpenChat(one.userId) }) {
                Pill("Chat", strong = false) { onOpenChat(one.userId) }
                IconAction(Icons.Close, "Remove ${one.name}", { removing = one.userId to one.name }, enabled = !state.busy)
            }
        }
    }

    Heading("Groups", "New group") { dialog = "new" }
    RowsCard(people.groups.filter { it.accepted }) { group ->
        val joined = group.members.count { it.accepted }
        PersonRow(
            null, group.name,
            "$joined joined" + (if (group.public) " · Public" else "") + if (group.isAdmin) " · You are the admin" else "",
            { onOpenChat("group:${group.groupId}") },
        ) { Pill("Members", strong = false) { members = group } }
    }
    Pill("Find a public group", Icons.Search, strong = false) { dialog = "find" }

    Heading("From your contacts")
    val already = people.people.map { it.userId }.toSet()
    val news = found?.filter { it.userId !in already }
    if (!mayRead) {
        InfoCard {
            Text(
                "Sharely can look which of your contacts use it. It sends the email addresses in your contacts to " +
                    "your Sharely server, which compares them and does not keep them. While you allow it, it looks again once a day when you open this tab.",
                style = MaterialTheme.typography.bodySmall,
            )
            WideButton("Find friends from contacts") { permission.launch(Manifest.permission.READ_CONTACTS) }
        }
    } else if (news.isNullOrEmpty()) {
        Hint(if (found == null) "Looking through your contacts…" else "None of your other contacts use Sharely yet.")
    } else {
        RowsCard(news) { one ->
            val called = book.firstOrNull { one.contact in it.emails }?.name
            PersonRow(one.avatar, called ?: one.username, if (called == null) one.contact else "${one.username} on Sharely") {
                Pill("Add", strong = false, enabled = !state.busy) { act("Asking…", "Request sent.") { client.askPerson(one.username) } }
            }
        }
    }
    // Who is there already is not invited.
    val here = found?.map { it.contact }?.toSet()
    val others = if (here == null) emptyList() else book.filter { one -> one.emails.none { it in here } }
    if (others.isNotEmpty()) {
        Heading("Invite others")
        OutlinedTextField(search, { search = it }, Modifier.fillMaxWidth(), placeholder = { Text("Search your contacts") }, singleLine = true)
        val fits = others.filter { it.name.contains(search.trim(), ignoreCase = true) }
        RowsCard(fits.take(if (search.isBlank()) 5 else 20)) { one ->
            PersonRow(null, one.name, one.emails.firstOrNull() ?: one.phone) {
                Pill("Invite", strong = false) {
                    vm.viewModelScope.launch {
                        val me = runCatching { io { client.loginInfo()?.username } }.getOrNull()
                        context.invite(one, Sharely.get(context).serverUrl.orEmpty(), me)
                    }
                }
            }
        }
        Hint("Opens your mail or messages with an invitation. Nothing is sent until you send it.")
    }
    CheckRow("Let others find me by my email address", people.findable) { on -> act("Saving…") { client.setFindable(on) } }

    if (people.blocked.isNotEmpty()) {
        Heading("Blocked")
        RowsCard(people.blocked) { one ->
            PersonRow(one.avatar, one.name, null) {
                Pill("Unblock", strong = false, enabled = !state.busy) { act("Unblocking…") { client.setBlocked(one.userId, false) } }
            }
        }
    }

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
