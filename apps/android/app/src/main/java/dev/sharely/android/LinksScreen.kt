package dev.sharely.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.foundation.text.KeyboardOptions
import androidx.lifecycle.viewmodel.compose.viewModel
import java.io.File

/** Links anyone can open in a browser; the key is only in the link. */
@Composable
fun LinksScreen(sharely: Sharely) {
    val context = LocalContext.current
    val linksViewModel: LinksViewModel = viewModel(factory = LinksViewModel.factory(context, sharely))
    val state = linksViewModel.state
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        linksViewModel.setPicked(uri)
        if (uri != null) linksViewModel.showMessage("Chosen: ${context.displayName(uri)}")
    }
    val saver = rememberLauncherForActivityResult(SaveReceivedFile()) { uri ->
        val opened = state.opened ?: return@rememberLauncherForActivityResult
        if (uri != null) linksViewModel.saveOpened(opened, uri)
    }

    androidx.compose.runtime.LaunchedEffect(linksViewModel) { linksViewModel.refresh() }

    ScreenColumn {
        SectionTitle("New link")
        WideButton("Choose file", enabled = !state.busy) { picker.launch(arrayOf("*/*")) }
        Row {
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
                Text("Share this link now: it cannot be shown again.", style = MaterialTheme.typography.titleSmall)
                Text(url, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                Row {
                    TextButton(onClick = { context.copyText("Sharely link", url) }) { Text("Copy") }
                    TextButton(onClick = { context.shareText(url) }) { Text("Share") }
                    TextButton(onClick = linksViewModel::dismissCreatedLink) { Text("Done") }
                }
            }
        }

        SectionTitle("Your links")
        WideButton("Refresh", enabled = !state.busy) { linksViewModel.refresh() }
        if (state.links.isEmpty()) Text("No live links.", style = MaterialTheme.typography.bodySmall)
        state.links.forEach { link ->
            androidx.compose.runtime.key(link.linkId.toHex()) {
                SwipeToDelete(enabled = !state.busy, onDelete = { linksViewModel.requestDelete(link) }) {
                    InfoCard {
                        Text(formatBytes(link.sizeBytes), style = MaterialTheme.typography.titleSmall)
                        Text(
                            "Downloads: ${link.downloadCount}/${link.maxDownloads?.toString() ?: "unlimited"} · until ${link.expiresAt.take(10)}",
                            style = MaterialTheme.typography.bodySmall,
                        )
                        TextButton(enabled = !state.busy, onClick = { linksViewModel.requestDelete(link) }) { Text("Delete") }
                    }
                }
            }
        }

        SectionTitle("Open a link")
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
            WideButton("Save ${link.fileName}…", enabled = !state.busy) {
                val file = File(link.path)
                saver.launch(ReceivedFile(file, mediaTypeOf(file.name)))
            }
        }
        state.message?.let { message ->
            Text(message, color = if (state.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant)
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
