package dev.sharely.android

import android.net.Uri
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.ui.platform.LocalContext
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.MailboxEntry
import uniffi.sharely_ffi.RecipientGroupInfo
import java.io.File

/** Files sent through the server, for when the other device is not nearby. */
@Composable
fun InboxScreen(sharely: Sharely) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var picked by remember { mutableStateOf<Uri?>(null) }
    var contacts by remember { mutableStateOf<List<ContactInfo>>(emptyList()) }
    var groups by remember { mutableStateOf<List<RecipientGroupInfo>>(emptyList()) }
    var inbox by remember { mutableStateOf<List<MailboxEntry>>(emptyList()) }
    var received by remember { mutableStateOf<File?>(null) }
    DisposableEffect(Unit) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action != TransferService.ACTION_RESULT) return
                state.busy = false
                val error = intent.getStringExtra(TransferService.EXTRA_ERROR)
                if (error != null) {
                    state.show(error, error = true)
                    return
                }
                intent.getStringExtra(TransferService.EXTRA_FILE)?.let { received = File(it) }
                val id = intent.getByteArrayExtra(TransferService.EXTRA_SHARE_ID)
                if (id != null) {
                    inbox = inbox.filterNot { it.shareId.contentEquals(id) }
                    state.show("Received. Save it somewhere to open it.")
                }
            }
        }
        context.registerTransferReceiver(receiver)
        onDispose { context.unregisterReceiver(receiver) }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        picked = uri
        if (uri != null) state.show("Chosen: ${context.displayName(uri)}")
    }
    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        val file = received ?: return@rememberLauncherForActivityResult
        if (uri != null) {
            scope.perform(state, "Saving…") {
                io { context.copyToUri(file, uri) }
                "Saved."
            }
        }
    }

    fun send(label: String, upload: (String) -> uniffi.sharely_ffi.MailboxSendInfo) {
        val uri = picked ?: return
        scope.perform(state, "Encrypting and uploading…") {
            val info = io {
                val source = context.copyToCache(uri)
                try {
                    upload(source.absolutePath)
                } finally {
                    source.parentFile?.deleteRecursively()
                }
            }
            picked = null
            "Sent ${formatBytes(info.sizeBytes)} to $label (${info.recipientDevices} device(s))."
        }
    }

    fun refresh() {
        scope.perform(state, "Checking the inbox…") {
            // Synced-folder files are fetched from the Folders tab.
            val all = io { sharely.client.mailboxInbox() }
            inbox = all.filter { it.folderTitle == null }
            val forFolders = all.size - inbox.size
            when {
                inbox.isNotEmpty() -> null
                forFolders > 0 -> "Nothing waiting here. $forFolders folder file(s) can be opened from Folders."
                else -> "Nothing waiting."
            }
        }
    }

    LaunchedEffect(Unit) {
        contacts = runCatching { io { sharely.client.listContacts() } }.getOrDefault(emptyList())
        groups = runCatching { io { sharely.client.listRecipientGroups() } }.getOrDefault(emptyList())
        refresh()
    }

    ScreenColumn {
        SectionTitle("Send")
        WideButton("Choose file", enabled = !state.busy) { picker.launch(arrayOf("*/*")) }
        WideButton("Send to my other devices", enabled = !state.busy && picked != null, state = state) {
            send("your devices") { path -> sharely.client.sendToOwnDevicesViaMailbox(path, CHUNK_SIZE) }
        }
        contacts.forEach { contact ->
            OutlinedButton(
                onClick = {
                    send(contact.name) { path ->
                        sharely.client.sendToContactViaMailbox(path, CHUNK_SIZE, contact.contactId)
                    }
                },
                enabled = !state.busy && picked != null,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Send to ${contact.name}") }
        }
        groups.forEach { group ->
            OutlinedButton(
                onClick = {
                    send(group.name) { path ->
                        sharely.client.sendToGroupViaMailbox(path, CHUNK_SIZE, group.groupId)
                    }
                },
                enabled = !state.busy && picked != null,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Send to group ${group.name}") }
        }

        SectionTitle("Inbox")
        WideButton("Check inbox", enabled = !state.busy) { refresh() }
        inbox.forEach { entry ->
            InfoCard {
                Text(
                    "From ${entry.senderName ?: "an unknown device"}",
                    style = MaterialTheme.typography.titleSmall,
                )
                Text(formatBytes(entry.sizeBytes))
                if (entry.senderName == null) {
                    Text("Add the sender as a contact before you can receive this.", style = MaterialTheme.typography.bodySmall)
                }
                TextButton(enabled = !state.busy && entry.senderName != null, onClick = {
                    state.busy = true
                    state.show("Downloading and decrypting…")
                    TransferService.start(context, TransferService.OP_MAILBOX, shareId = entry.shareId)
                }) { Text("Receive") }
            }
        }
        received?.let { file ->
            WideButton("Save received file…", enabled = !state.busy) { saver.launch("sharely-file") }
            Text(formatBytes(file.length().toULong()), style = MaterialTheme.typography.bodySmall)
        }
        StatusLine(state)
    }
}
