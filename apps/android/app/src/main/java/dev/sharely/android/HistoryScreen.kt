package dev.sharely.android

import android.text.format.DateUtils
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.Modifier
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.viewmodel.compose.viewModel
import uniffi.sharely_ffi.TransferDirection
import uniffi.sharely_ffi.TransferRecord
import uniffi.sharely_ffi.TransferRoute
import java.io.File

/** What this device sent and received, newest first. Kept only on this device. */
@Composable
fun HistoryScreen(sharely: Sharely, onBack: () -> Unit) {
    val context = LocalContext.current
    val historyViewModel: HistoryViewModel = viewModel(
        factory = HistoryViewModel.factory(context, sharely),
    )
    val state = historyViewModel.state
    var only by remember { mutableIntStateOf(0) }
    var clearing by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf<ReceivedFile?>(null) }
    val saver = rememberLauncherForActivityResult(SaveReceivedFile()) { uri ->
        val file = saving?.file ?: return@rememberLauncherForActivityResult
        if (uri != null) {
            historyViewModel.saveReceived(file, uri)
        }
    }

    LaunchedEffect(historyViewModel) { historyViewModel.refresh() }
    LaunchedEffect(state.uploads.isNotEmpty()) { historyViewModel.watchUploads() }

    Column(Modifier.fillMaxSize()) {
        TopLine("Files", onBack) { if (state.transfers.isNotEmpty()) Pill("Clear", strong = false, enabled = !state.busy) { clearing = true } }
        Page {
            Segments(listOf("All", "Sent", "Received"), only) { only = it }
            if (state.uploads.isNotEmpty()) {
                Heading("Uploading", "Go on") { historyViewModel.resumeUploads() }
                RowsCard(state.uploads) { send ->
                    CardRow(
                        "${formatBytes(send.sizeBytes)} for ${send.recipientDevices} ${if (send.recipientDevices == 1u) "device" else "devices"}",
                        "Goes on when you leave the app",
                        progress = if (send.chunkCount == 0u) 0f else send.uploadedChunks.toFloat() / send.chunkCount.toFloat(),
                        start = { KindBadge(Kind.FILES) },
                    ) { IconAction(Icons.Close, "Cancel this upload", { historyViewModel.cancelUpload(send) }, enabled = !state.busy) }
                }
            }
            val shown = state.transfers.filter {
                only == 0 || (it.direction == TransferDirection.SENT) == (only == 1)
            }
            if (shown.isEmpty()) Hint(if (state.busy) "Looking…" else "Nothing here yet.")
            shown.groupBy { dayName(it.atUnix) }.forEach { (day, transfers) ->
                Heading(day)
                RowsCard(transfers) { transfer ->
                    androidx.compose.runtime.key(transfer.id) {
                        val kept = transfer.path?.let(::File)?.takeIf {
                            transfer.direction == TransferDirection.RECEIVED && transfer.succeeded && it.isFile
                        }
                        var menu by remember { mutableStateOf(false) }
                        TransferRow(transfer, onClick = kept?.let { file -> { context.openReceived(file, transfer.fileName.ifEmpty { file.name }) } }) {
                            Box {
                                IconAction(Icons.More, "More for ${transfer.fileName}", { menu = true })
                                DropdownMenu(menu, { menu = false }) {
                                    if (kept != null) DropdownMenuItem({ Text("Save a copy…") }, {
                                        menu = false
                                        val received = ReceivedFile(kept, mediaTypeOf(kept.name))
                                        saving = received
                                        saver.launch(received)
                                    })
                                    DropdownMenuItem({ Text("Take off this list") }, {
                                        menu = false
                                        historyViewModel.forget(transfer)
                                    })
                                }
                            }
                        }
                    }
                }
            }
            state.message?.let { Hint(it, state.isError) }
            Hint("This list is kept only on this phone.")
        }
    }

    if (clearing) {
        ConfirmDialog(
            title = "Clear the history?",
            text = "Files you received stay where they are.",
            confirm = "Clear",
            onConfirm = {
                clearing = false
                historyViewModel.clear()
            },
            onDismiss = { clearing = false },
        )
    }
}

fun describe(transfer: TransferRecord): String {
    val who = transfer.peerName ?: when (transfer.route) {
        TransferRoute.LINK -> "a link"
        else -> "a device"
    }
    val direction = if (transfer.direction == TransferDirection.SENT) "To" else "From"
    val size = if (transfer.sizeBytes > 0u) " · ${formatBytes(transfer.sizeBytes)}" else ""
    return "$direction $who$size · ${DateUtils.getRelativeTimeSpanString(transfer.atUnix * 1000)}"
}
