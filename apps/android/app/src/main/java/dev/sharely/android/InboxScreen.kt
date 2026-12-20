package dev.sharely.android

import android.Manifest
import android.content.pm.PackageManager
import android.net.Uri
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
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
import kotlinx.coroutines.delay
import androidx.compose.ui.Modifier
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.ui.platform.LocalContext
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.MailboxEntry
import uniffi.sharely_ffi.RecipientGroupInfo
import uniffi.sharely_ffi.BackgroundSendInfo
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
    var backgroundSends by remember { mutableStateOf<List<BackgroundSendInfo>>(emptyList()) }
    var canceling by remember { mutableStateOf<BackgroundSendInfo?>(null) }
    var received by remember { mutableStateOf<ReceivedFile?>(null) }
    /** A receive is running in TransferService. */
    var receiving by remember { mutableStateOf(false) }
    DisposableEffect(Unit) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action != TransferService.ACTION_RESULT) return
                state.busy = false
                receiving = false
                val error = intent.getStringExtra(TransferService.EXTRA_ERROR)
                if (error != null) {
                    // A cancel the user asked for is not a failure.
                    state.show(error, error = !intent.getBooleanExtra(TransferService.EXTRA_CANCELLED, false))
                    return
                }
                intent.getStringExtra(TransferService.EXTRA_FILE)?.let {
                    val mediaType = intent.getStringExtra(TransferService.EXTRA_MEDIA_TYPE) ?: "application/octet-stream"
                    received = ReceivedFile(File(it), mediaType)
                }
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
    val saver = rememberLauncherForActivityResult(SaveReceivedFile()) { uri ->
        val file = received?.file ?: return@rememberLauncherForActivityResult
        if (uri != null) {
            scope.perform(state, "Saving…") {
                io { context.copyToUri(file, uri) }
                "Saved."
            }
        }
    }
    var pendingShareId by remember { mutableStateOf<ByteArray?>(null) }
    fun startMailboxReceive(shareId: ByteArray) {
        receiving = true
        pendingShareId = null
        state.busy = true
        state.show("Downloading and decrypting…")
        TransferService.start(context, TransferService.OP_MAILBOX, shareId = shareId)
    }
    val notificationPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val shareId = pendingShareId ?: return@rememberLauncherForActivityResult
        if (granted) startMailboxReceive(shareId)
        else {
            pendingShareId = null
            state.show("Allow notifications so Sharely can show transfer progress while receiving.", error = true)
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

    fun sendInBackground(label: String, upload: (String, String) -> uniffi.sharely_ffi.BackgroundSendInfo) {
        val uri = picked ?: return
        scope.perform(state, "Encrypting and queueing for $label…") {
            val info = io {
                val source = context.copyToCache(uri)
                val staging = File(context.filesDir, "mailbox-staging")
                try {
                    check(staging.isDirectory || staging.mkdirs()) { "Could not create the upload staging folder." }
                    upload(source.absolutePath, staging.absolutePath)
                } finally {
                    source.parentFile?.deleteRecursively()
                }
            }
            picked = null
            backgroundSends = io { sharely.client.backgroundSends() }
            "Queued ${formatBytes(info.sizeBytes)} for $label (${info.recipientDevices} device(s)). Upload continues in the background."
        }
    }

    LaunchedEffect(backgroundSends.isNotEmpty()) {
        while (backgroundSends.isNotEmpty()) {
            delay(2_000)
            runCatching { io { sharely.client.backgroundSends() } }
                .onSuccess { backgroundSends = it }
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
        backgroundSends = runCatching { io { sharely.client.backgroundSends() } }.getOrDefault(emptyList())
        refresh()
    }

    ScreenColumn {
        SectionTitle("Send")
        WideButton("Choose file", enabled = !state.busy) { picker.launch(arrayOf("*/*")) }
        WideButton("Send to my other devices", enabled = !state.busy && picked != null, state = state) {
            sendInBackground("your devices") { path, staging ->
                sharely.client.sendToOwnDevicesInBackground(path, CHUNK_SIZE, staging)
            }
        }
        contacts.forEach { contact ->
            OutlinedButton(
                onClick = {
                    sendInBackground(contact.name) { path, staging ->
                        sharely.client.sendToContactInBackground(path, CHUNK_SIZE, contact.contactId, staging)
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

        if (backgroundSends.isNotEmpty()) {
            SectionTitle("Background uploads")
            OutlinedButton(enabled = !state.busy, onClick = {
                scope.perform(state, "Resuming uploads…") {
                    io { sharely.client.resumeBackgroundSends() }
                    backgroundSends = io { sharely.client.backgroundSends() }
                    "Pending uploads were queued again."
                }
            }, modifier = Modifier.fillMaxWidth()) { Text("Resume pending uploads") }
            backgroundSends.forEach { send ->
                InfoCard {
                    Text("Upload ${send.shareId.toHex().take(12)}", style = MaterialTheme.typography.titleSmall)
                    Text("${send.uploadedChunks} of ${send.chunkCount} chunks uploaded · ${formatBytes(send.sizeBytes)} · ${send.recipientDevices} device(s)")
                    TextButton(enabled = !state.busy, onClick = { canceling = send }) { Text("Cancel upload") }
                }
            }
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
                    if (Build.VERSION.SDK_INT >= 33 &&
                        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
                    ) {
                        pendingShareId = entry.shareId
                        notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
                    } else startMailboxReceive(entry.shareId)
                }) { Text("Receive") }
            }
        }
        received?.let { file ->
            WideButton("Save ${file.file.name}…", enabled = !state.busy) { saver.launch(file) }
            Text(formatBytes(file.file.length().toULong()), style = MaterialTheme.typography.bodySmall)
        }
        StatusLine(state)
        ReceiveProgress(state, receiving)
    }

    canceling?.let { send ->
        ConfirmDialog(
            title = "Cancel upload?",
            text = "Sharely will withdraw this mailbox share and remove its staged chunks. Recipients will not be able to receive it.",
            confirm = "Cancel upload",
            onConfirm = {
                canceling = null
                scope.perform(state, "Cancelling upload…") {
                    io { sharely.client.cancelBackgroundSend(send.shareId) }
                    sharely.cancelBackgroundWork(send.shareId, send.chunkCount)
                    backgroundSends = io { sharely.client.backgroundSends() }
                    "Upload cancelled."
                }
            },
            onDismiss = { canceling = null },
        )
    }
}
