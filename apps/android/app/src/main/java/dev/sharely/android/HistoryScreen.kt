package dev.sharely.android

import android.text.format.DateUtils
import android.webkit.MimeTypeMap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.platform.LocalContext
import uniffi.sharely_ffi.TransferDirection
import uniffi.sharely_ffi.TransferRecord
import uniffi.sharely_ffi.TransferRoute
import java.io.File

/** What this device sent and received, newest first. Kept only on this device. */
@Composable
fun HistoryScreen(sharely: Sharely) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var transfers by remember { mutableStateOf<List<TransferRecord>>(emptyList()) }
    var clearing by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf<ReceivedFile?>(null) }
    val saver = rememberLauncherForActivityResult(SaveReceivedFile()) { uri ->
        val file = saving?.file ?: return@rememberLauncherForActivityResult
        if (uri != null) {
            scope.perform(state, "Saving…") {
                io { context.copyToUri(file, uri) }
                "Saved."
            }
        }
    }

    fun reload() {
        scope.perform(state, "Loading…") {
            transfers = io { sharely.client.transferHistory(HISTORY_LIMIT) }
            null
        }
    }
    LaunchedEffect(Unit) { reload() }

    ScreenColumn {
        SectionTitle("History")
        Text("What this device sent and received. Kept only on this device.", style = MaterialTheme.typography.bodySmall)
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedButton(enabled = !state.busy, onClick = { reload() }) { Text("Refresh") }
            TextButton(enabled = !state.busy && transfers.isNotEmpty(), onClick = { clearing = true }) { Text("Clear") }
        }
        if (transfers.isEmpty()) Text("Nothing sent or received yet.", style = MaterialTheme.typography.bodySmall)
        transfers.forEach { transfer ->
            key(transfer.id) {
                InfoCard {
                    Text(
                        "${if (transfer.direction == TransferDirection.SENT) "↑" else "↓"} " +
                            transfer.fileName.ifEmpty { "Unknown file" },
                        style = MaterialTheme.typography.titleSmall,
                    )
                    Text(describe(transfer), style = MaterialTheme.typography.bodySmall)
                    if (!transfer.succeeded) {
                        Text(
                            "Failed: ${transfer.error ?: "unknown error"}",
                            color = MaterialTheme.colorScheme.error,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    Row {
                        val saved = transfer.path?.let(::File)?.takeIf {
                            transfer.direction == TransferDirection.RECEIVED && transfer.succeeded && it.isFile
                        }
                        if (saved != null) {
                            TextButton(enabled = !state.busy, onClick = {
                                val received = ReceivedFile(saved, mediaTypeOf(saved))
                                saving = received
                                saver.launch(received)
                            }) { Text("Save…") }
                        }
                        TextButton(enabled = !state.busy, onClick = {
                            scope.perform(state, "Forgetting…") {
                                io { sharely.client.deleteTransfer(transfer.id) }
                                transfers = transfers.filterNot { it.id == transfer.id }
                                null
                            }
                        }) { Text("Forget") }
                    }
                }
            }
        }
        StatusLine(state)
    }

    if (clearing) {
        ConfirmDialog(
            title = "Clear the history?",
            text = "Files you received stay where they are.",
            confirm = "Clear",
            onConfirm = {
                scope.perform(state, "Clearing…") {
                    io { sharely.client.clearTransferHistory() }
                    transfers = emptyList()
                    "History cleared."
                }
            },
            onDismiss = { clearing = false },
        )
    }
}

private val HISTORY_LIMIT = 200u

/** "Sent to Bob · mailbox · 1.2 MB · 5 minutes ago". */
private fun describe(transfer: TransferRecord): String {
    val who = transfer.peerName ?: when (transfer.route) {
        TransferRoute.LINK -> "a link"
        else -> "a device"
    }
    val direction = if (transfer.direction == TransferDirection.SENT) "Sent to" else "Received from"
    val route = when (transfer.route) {
        TransferRoute.NEARBY -> "nearby"
        TransferRoute.INTERNET -> "internet"
        TransferRoute.MAILBOX -> "mailbox"
        TransferRoute.LINK -> "link"
    }
    val size = if (transfer.sizeBytes > 0u) " · ${formatBytes(transfer.sizeBytes)}" else ""
    val time = DateUtils.getRelativeTimeSpanString(transfer.atUnix * 1000)
    return "$direction $who · $route$size · $time"
}

private fun mediaTypeOf(file: File): String =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase())
        ?: "application/octet-stream"
