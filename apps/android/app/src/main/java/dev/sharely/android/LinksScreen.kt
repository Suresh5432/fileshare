package dev.sharely.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.foundation.text.KeyboardOptions
import androidx.lifecycle.viewmodel.compose.viewModel
import java.io.File

/** Links anyone can open in a browser; the key is only in the link. */
@Composable
fun LinksScreen(sharely: Sharely, chosen: PickedFile?, scanned: String?, onScannedTaken: () -> Unit, onBack: () -> Unit) {
    val context = LocalContext.current
    val linksViewModel: LinksViewModel = viewModel(factory = LinksViewModel.factory(context, sharely))
    val state = linksViewModel.state
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        linksViewModel.setPicked(uri)
    }
    val saver = rememberLauncherForActivityResult(SaveReceivedFile()) { uri ->
        val opened = state.opened ?: return@rememberLauncherForActivityResult
        if (uri != null) linksViewModel.saveOpened(opened, uri)
    }

    androidx.compose.runtime.LaunchedEffect(linksViewModel) { linksViewModel.refresh() }

    androidx.compose.runtime.LaunchedEffect(chosen) {
        if (chosen != null) linksViewModel.setPicked(chosen.uri)
    }
    androidx.compose.runtime.LaunchedEffect(scanned) {
        if (scanned != null) {
            linksViewModel.setOpenUrl(scanned)
            onScannedTaken()
        }
    }

    Column(Modifier.fillMaxSize()) {
    TopLine("Links", onBack)
    Page {
        Heading("Make a link")
        Column(Modifier.fillMaxWidth().card()) {
            val picked = state.picked?.let { uri -> remember(uri) { context.pickedFile(uri) } }
            CardRow(
                picked?.name ?: "Choose a file", picked?.let { formatBytes(it.size.toULong()) } ?: "Anyone with the link can open it, no app needed",
                onClick = { picker.launch(arrayOf("*/*")) }, enabled = !state.busy,
                start = { if (picked != null) FilePicture(picked) else Badge(Icons.Add, ButtonBlue, MaterialTheme.shapes.extraSmall) },
            ) { Drawing(Icons.Next, 18.dp) }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            OutlinedTextField(
                value = state.expiresDays,
                onValueChange = { linksViewModel.setExpiresDays(it.filter(Char::isDigit)) },
                label = { Text("Days to keep") },
                placeholder = { Text("plan maximum") },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                singleLine = true,
                modifier = Modifier.weight(1f),
            )
            OutlinedTextField(
                value = state.maxDownloads,
                onValueChange = { linksViewModel.setMaxDownloads(it.filter(Char::isDigit)) },
                label = { Text("Max downloads") },
                placeholder = { Text("unlimited") },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                singleLine = true,
                modifier = Modifier.weight(1f),
            )
        }
        WideButton("Create link", enabled = !state.busy && state.picked != null) {
            linksViewModel.createLink()
        }
        state.createdUrl?.let { url ->
            InfoCard {
                Text("Your link is ready", style = MaterialTheme.typography.titleSmall)
                Text(url, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                QrImage(url)
                Row {
                    TextButton(onClick = { context.copyText("Sharely link", url) }) { Text("Copy") }
                    TextButton(onClick = { context.shareText(url) }) { Text("Share") }
                    TextButton(onClick = linksViewModel::dismissCreatedLink) { Text("Done") }
                }
            }
        }

        Heading("My links", "Refresh") { linksViewModel.refresh() }
        if (state.links.isEmpty()) Hint("No links yet.")
        state.links.forEach { link ->
            androidx.compose.runtime.key(link.linkId.toHex()) {
                SwipeToDelete(enabled = !state.busy, onDelete = { linksViewModel.requestDelete(link) }) {
                    InfoCard {
                        var code by remember { androidx.compose.runtime.mutableStateOf(false) }
                        Text(link.name ?: formatBytes(link.sizeBytes), style = MaterialTheme.typography.titleSmall)
                        if (link.name != null) Text(formatBytes(link.sizeBytes), style = MaterialTheme.typography.bodySmall)
                        Text(
                            "Downloads: ${link.downloadCount}/${link.maxDownloads?.toString() ?: "unlimited"} · until ${link.expiresAt.take(10)}",
                            style = MaterialTheme.typography.bodySmall,
                        )
                        val url = link.url
                        if (url != null && code) QrImage(url)
                        Row {
                            if (url != null) {
                                TextButton(onClick = { context.copyText("Sharely link", url) }) { Text("Copy") }
                                TextButton(onClick = { context.shareText(url) }) { Text("Share") }
                                TextButton(onClick = { code = !code }) { Text(if (code) "Hide QR" else "QR") }
                            }
                            TextButton(enabled = !state.busy, onClick = { linksViewModel.requestDelete(link) }) { Text("Delete") }
                        }
                        if (url == null) Text("Made on another device, which keeps the link itself.", style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }

        Heading("Open a link")
        OutlinedTextField(
            value = state.openUrl,
            onValueChange = linksViewModel::setOpenUrl,
            label = { Text("Sharely link") },
            modifier = Modifier.fillMaxWidth(),
        )
        WideButton("Download", enabled = !state.busy && state.openUrl.isNotBlank()) {
            linksViewModel.openLink()
        }
        state.opened?.let { link ->
            WideButton("Open ${link.fileName}", enabled = !state.busy) { context.openReceived(File(link.path), link.fileName) }
            if (state.unsaved) WideButton("Save ${link.fileName}…", enabled = !state.busy) {
                val file = File(link.path)
                saver.launch(ReceivedFile(file, mediaTypeOf(file.name)))
            }
        }
        state.message?.let { message ->
            Hint(message, state.isError)
        }
    }
    }

    state.deleting?.let { link ->
        ConfirmDialog(
            title = "Delete this link?",
            text = "Anyone who has it will no longer be able to download the file.",
            confirm = "Delete",
            onConfirm = { linksViewModel.deleteLink(link) },
            onDismiss = linksViewModel::cancelDelete,
        )
    }
}
