package dev.sharely.android

import android.Manifest
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.ContextCompat
import androidx.lifecycle.viewmodel.compose.viewModel

/** Files sent through the server, for when the other device is not nearby. */
@Composable
fun InboxScreen(sharely: Sharely) {
    val context = LocalContext.current
    val inboxViewModel: InboxViewModel = viewModel(
        factory = InboxViewModel.factory(context, sharely),
    )
    val state = inboxViewModel.state
    val requests by IncomingFiles.requests.collectAsState()
    DisposableEffect(inboxViewModel) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                inboxViewModel.onTransferResult(intent)
            }
        }
        context.registerTransferReceiver(receiver)
        onDispose { context.unregisterReceiver(receiver) }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        inboxViewModel.setPicked(uri)
    }
    val saver = rememberLauncherForActivityResult(SaveReceivedFile()) { uri ->
        val file = state.received ?: return@rememberLauncherForActivityResult
        if (uri != null) inboxViewModel.saveReceived(file, uri)
    }
    val notificationPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        inboxViewModel.onNotificationPermission(granted)
    }

    LaunchedEffect(inboxViewModel) { inboxViewModel.load() }
    LaunchedEffect(state.backgroundSends.isNotEmpty()) {
        if (state.backgroundSends.isNotEmpty()) inboxViewModel.pollBackgroundSends()
    }

    fun mustAskForNotifications() = Build.VERSION.SDK_INT >= 33 &&
        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED

    fun accept(request: IncomingRequest) {
        if (mustAskForNotifications()) {
            inboxViewModel.requestAccept(request)
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else inboxViewModel.accept(request)
    }

    fun receive(shareId: ByteArray) {
        if (mustAskForNotifications()) {
            inboxViewModel.requestReceive(shareId)
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else inboxViewModel.startReceive(shareId)
    }

    ScreenColumn {
        requests.forEach { request ->
            InfoCard {
                Text("${request.senderName} wants to send you a file", style = MaterialTheme.typography.titleSmall)
                Text("It comes straight from that device over the internet.", style = MaterialTheme.typography.bodySmall)
                Row {
                    TextButton(enabled = !state.busy, onClick = { accept(request) }) { Text("Receive") }
                    TextButton(onClick = { inboxViewModel.dismiss(request) }) { Text("Not now") }
                }
            }
        }

        SectionTitle("Send")
        WideButton("Choose file", enabled = !state.busy) { picker.launch(arrayOf("*/*")) }
        WideButton("Send to my other devices", enabled = !state.busy && state.picked != null) {
            inboxViewModel.sendToOwn()
        }
        state.contacts.forEach { contact ->
            OutlinedButton(
                onClick = { inboxViewModel.sendToContact(contact) },
                enabled = !state.busy && state.picked != null,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Send to ${contact.name}") }
        }
        val chats by Chats.list.collectAsState()
        chats?.people?.groups.orEmpty().filter { it.canWrite }.forEach { group ->
            OutlinedButton(
                onClick = { inboxViewModel.sendToSharedGroup(group) },
                enabled = !state.busy && state.picked != null,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Send to group ${group.name}") }
        }
        state.groups.forEach { group ->
            OutlinedButton(
                onClick = { inboxViewModel.sendToGroup(group) },
                enabled = !state.busy && state.picked != null,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Send to contact group ${group.name}") }
        }

        if (state.internetDevices.isNotEmpty()) {
            SectionTitle("Send directly over the internet")
            Text(
                "Goes straight to one device and is not stored on the server, so it does not count against your plan. " +
                    "The other device has to accept it within ${INTERNET_WAIT_SECONDS / 60} minutes. If the two cannot " +
                    "connect directly, a public relay passes on the encrypted data: it sees both internet addresses, " +
                    "not the file.",
                style = MaterialTheme.typography.bodySmall,
            )
            state.internetDevices.forEach { device ->
                OutlinedButton(
                    onClick = { inboxViewModel.sendOverInternet(device) },
                    enabled = !state.busy && state.picked != null,
                    modifier = Modifier.fillMaxWidth(),
                ) { Text("Send to ${device.label}") }
            }
            ReceiveProgress(state.sendingTo != null, cancelLabel = "Cancel send")
        }

        if (state.backgroundSends.isNotEmpty()) {
            SectionTitle("Background uploads")
            OutlinedButton(
                enabled = !state.busy,
                onClick = inboxViewModel::resumeUploads,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Resume pending uploads") }
            state.backgroundSends.forEach { send ->
                InfoCard {
                    Text("Upload ${send.shareId.toHex().take(12)}", style = MaterialTheme.typography.titleSmall)
                    Text("${send.uploadedChunks} of ${send.chunkCount} chunks uploaded · ${formatBytes(send.sizeBytes)} · ${send.recipientDevices} device(s)")
                    Row {
                        TextButton(enabled = !state.busy, onClick = { inboxViewModel.retryUpload(send) }) { Text("Retry") }
                        TextButton(enabled = !state.busy, onClick = { inboxViewModel.requestCancel(send) }) { Text("Cancel upload") }
                    }
                }
            }
        }

        SectionTitle("Inbox")
        WideButton("Check inbox", enabled = !state.busy) { inboxViewModel.refresh() }
        state.inbox.forEach { entry ->
            InfoCard {
                Text("From ${entry.senderName ?: "an unknown device"}", style = MaterialTheme.typography.titleSmall)
                Text(formatBytes(entry.sizeBytes))
                if (entry.senderName == null) {
                    Text("Add the sender as a contact before you can receive this.", style = MaterialTheme.typography.bodySmall)
                }
                TextButton(
                    enabled = !state.busy && entry.senderName != null,
                    onClick = { receive(entry.shareId) },
                ) { Text("Receive") }
            }
        }
        state.received?.let { file ->
            WideButton("Save ${file.file.name}…", enabled = !state.busy) { saver.launch(file) }
            Text(formatBytes(file.file.length().toULong()), style = MaterialTheme.typography.bodySmall)
        }
        ReceiveProgress(state.receiving)
        state.message?.let { message ->
            Text(
                message,
                color = if (state.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }

    state.canceling?.let { send ->
        ConfirmDialog(
            title = "Cancel upload?",
            text = "Sharely will withdraw this mailbox share and remove its staged chunks. Recipients will not be able to receive it.",
            confirm = "Cancel upload",
            onConfirm = { inboxViewModel.cancelUpload(send) },
            onDismiss = inboxViewModel::cancelCancel,
        )
    }
}
