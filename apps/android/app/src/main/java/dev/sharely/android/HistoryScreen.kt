package dev.sharely.android

import android.text.format.DateUtils
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.width
import androidx.compose.ui.unit.dp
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
    // Holding a file starts choosing several, to save or delete together.
    var chosen by remember { mutableStateOf(emptySet<Long>()) }
    var deleting by remember { mutableStateOf(false) }
    val choosing = chosen.isNotEmpty()
    fun keptFile(transfer: TransferRecord) = transfer.path?.let(::File)?.takeIf {
        transfer.direction == TransferDirection.RECEIVED && transfer.succeeded && it.isFile
    }
    androidx.activity.compose.BackHandler(choosing) { chosen = emptySet() }
    val saver = rememberLauncherForActivityResult(SaveReceivedFile()) { uri ->
        val file = saving?.file ?: return@rememberLauncherForActivityResult
        if (uri != null) {
            historyViewModel.saveReceived(file, uri)
        }
    }

    LaunchedEffect(historyViewModel) { historyViewModel.refresh() }
    LaunchedEffect(state.transfers) { Met.look(context, state.transfers.filter { it.peerName == null }.map { it.peerDeviceId }) }
    LaunchedEffect(state.uploads.isNotEmpty()) { historyViewModel.watchUploads() }

    Column(Modifier.fillMaxSize()) {
        if (choosing) {
            val picked = state.transfers.filter { it.id in chosen }
            TopLine("${chosen.size} selected", { chosen = emptySet() }, close = true) {
                Pill("Save", enabled = !state.busy && picked.any { keptFile(it) != null }) {
                    historyViewModel.saveAll(picked.mapNotNull(::keptFile))
                    chosen = emptySet()
                }
                androidx.compose.foundation.layout.Spacer(Modifier.width(8.dp))
                Pill("Delete", strong = false, enabled = !state.busy) { deleting = true }
            }
        } else {
            TopLine("Files", onBack) { if (state.transfers.isNotEmpty()) Pill("Clear", strong = false, enabled = !state.busy) { clearing = true } }
        }
        Page {
            Segments(listOf("All", "Sent", "Received", "All devices"), only) {
                only = it
                chosen = emptySet()
                if (it == 3) historyViewModel.everywhere()
            }
            // Above the list, which can be long.
            state.message?.let { Hint(it, state.isError) }
            if (only == 3) {
                Everywhere(state, onOlder = { historyViewModel.everywhere(older = true) })
                return@Page
            }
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
            else if (choosing) Pill(if (shown.all { it.id in chosen }) "Select none" else "Select all", strong = false) {
                chosen = if (shown.all { it.id in chosen }) emptySet() else shown.map { it.id }.toSet()
            }
            else Hint("Hold a file to select several.")
            shown.groupBy { dayName(it.atUnix) }.forEach { (day, transfers) ->
                Heading(day)
                RowsCard(transfers) { transfer ->
                    androidx.compose.runtime.key(transfer.id) {
                        val kept = keptFile(transfer)
                        var menu by remember { mutableStateOf(false) }
                        val toggle = { chosen = if (transfer.id in chosen) chosen - transfer.id else chosen + transfer.id }
                        TransferRow(
                            transfer,
                            onClick = if (choosing) toggle else kept?.let { file -> { context.openReceived(file, transfer.fileName.ifEmpty { file.name }) } },
                            selected = if (choosing) transfer.id in chosen else null,
                            onHold = toggle,
                        ) {
                            if (!choosing) Box {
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
            Hint("This list is kept only on this phone.")
        }
    }

    if (deleting) {
        val picked = state.transfers.filter { it.id in chosen }
        ConfirmDialog(
            title = if (picked.size == 1) "Delete this file?" else "Delete ${picked.size} files?",
            text = "They leave this list, and Sharely's own copies of received files are deleted. Copies in Downloads and the files you sent stay.",
            confirm = "Delete",
            onConfirm = {
                deleting = false
                historyViewModel.delete(picked)
                chosen = emptySet()
            },
            onDismiss = { deleting = false },
        )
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

/** What all devices of the account sent and received. The server knows no names. */
@Composable
private fun Everywhere(state: HistoryUiState, onOlder: () -> Unit) {
    val all = state.everywhere ?: return
    if (all.isEmpty()) Hint("Nothing here yet.")
    all.groupBy { dayName(it.finishedAt) }.forEach { (day, transfers) ->
        Heading(day)
        RowsCard(transfers) { one ->
            val sent = one.direction == "sent"
            val seconds = (one.durationMs.toLong() / 1000).coerceAtLeast(1)
            CardRow(
                "${formatBytes(one.sizeBytes)} ${if (sent) "sent" else "received"}",
                "in ${DateUtils.formatElapsedTime(seconds)} · ${DateUtils.getRelativeTimeSpanString(one.finishedAt * 1000)}",
                start = { Badge(if (sent) Icons.Upload else Icons.Receive, Tint.green, androidx.compose.material3.MaterialTheme.shapes.extraSmall, tint = Tint.greenInk) },
            ) {}
        }
    }
    if (state.olderEverywhere) Pill("Show older", strong = false, enabled = !state.busy, onClick = onOlder)
    Hint("From every device and browser of your account. Your server knows only the size and time, not the file or who it went to.")
}

/** [met] is what a device that is no contact is called, if that is known. */
fun describe(transfer: TransferRecord, met: String? = null): String {
    val who = transfer.peerName ?: met ?: when (transfer.route) {
        TransferRoute.LINK -> "a link"
        else -> "a device"
    }
    val direction = if (transfer.direction == TransferDirection.SENT) "To" else "From"
    val size = if (transfer.sizeBytes > 0u) " · ${formatBytes(transfer.sizeBytes)}" else ""
    return "$direction $who$size · ${DateUtils.getRelativeTimeSpanString(transfer.atUnix * 1000)}"
}
