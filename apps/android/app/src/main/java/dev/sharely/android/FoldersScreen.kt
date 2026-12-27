package dev.sharely.android

import android.content.ActivityNotFoundException
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.viewmodel.compose.viewModel

/** Folders of files kept on all of the account's devices. */
@Composable
fun FoldersScreen(sharely: Sharely, onBack: () -> Unit) {
    val context = LocalContext.current
    val foldersViewModel: FoldersViewModel = viewModel(
        factory = FoldersViewModel.factory(context, sharely),
    )
    val state = foldersViewModel.state
    val filePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) foldersViewModel.addFile(uri)
    }
    val directoryPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) foldersViewModel.linkDirectory(uri)
    }
    val saver = rememberLauncherForActivityResult(SaveReceivedFile()) { uri ->
        val file = state.fileToSave ?: return@rememberLauncherForActivityResult
        if (uri == null) foldersViewModel.cancelSave() else foldersViewModel.saveTo(file, uri)
    }

    LaunchedEffect(foldersViewModel) { foldersViewModel.syncWhileVisible() }
    LaunchedEffect(state.fileToSave) {
        state.fileToSave?.let { saver.launch(it) }
    }
    LaunchedEffect(state.fileToOpen) {
        val file = state.fileToOpen ?: return@LaunchedEffect
        try {
            context.viewFile(file)
            foldersViewModel.opened()
        } catch (_: ActivityNotFoundException) {
            foldersViewModel.opened("No app on this device can open ${file.name}. Save a copy instead.")
        }
    }

    Column(Modifier.fillMaxSize()) {
    TopLine("My folders", onBack)
    Page {
        val current = state.current
        if (current == null) {
            Row {
                OutlinedTextField(
                    value = state.newTitle,
                    onValueChange = foldersViewModel::setNewTitle,
                    label = { Text("New folder name") },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
                TextButton(
                    enabled = !state.busy && state.newTitle.isNotBlank(),
                    onClick = foldersViewModel::create,
                ) { Text("Create") }
            }
            if (state.folders.isEmpty()) Hint("No folders yet.")
            RowsCard(state.folders) { folder ->
                LinkRow(folder.title.ifBlank { "Untitled" }, Icons.Folder, Tint.violet, Tint.violetInk) {
                    if (!state.busy) foldersViewModel.open(folder)
                }
            }
        } else {
            SectionTitle(current.title.ifBlank { "Untitled" })
            OutlinedTextField(
                value = state.subfolder,
                onValueChange = foldersViewModel::setSubfolder,
                label = { Text("Put new files in (optional), e.g. 2026/trip") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            if (state.linkedDirectory == null) {
                OutlinedButton(enabled = !state.busy, onClick = { directoryPicker.launch(null) }) {
                    Text("Sync a directory")
                }
            } else {
                InfoCard {
                    Text("Background directory sync is on.", style = MaterialTheme.typography.titleSmall)
                    Text(
                        "New and changed files upload periodically, at least every 15 minutes when Android allows background work. Removing a local file does not delete its synced copy.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    TextButton(enabled = !state.busy, onClick = foldersViewModel::stopDirectorySync) {
                        Text("Stop directory sync")
                    }
                }
            }
            WideButton("Add file", enabled = !state.busy) { filePicker.launch(arrayOf("*/*")) }
            if (state.files.isEmpty()) Text("This folder is empty.", style = MaterialTheme.typography.bodySmall)
            state.files.forEach { file ->
                val here = foldersViewModel.isAvailable(file)
                InfoCard {
                    Text(file.path, style = MaterialTheme.typography.titleSmall)
                    Text(
                        formatBytes(file.size) + if (here) " · on this device" else "",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Row {
                        TextButton(enabled = !state.busy, onClick = { foldersViewModel.openFile(file) }) {
                            Text("Open")
                        }
                        TextButton(enabled = !state.busy, onClick = { foldersViewModel.saveCopy(file) }) {
                            Text("Save a copy")
                        }
                        if (here) {
                            TextButton(enabled = !state.busy, onClick = { foldersViewModel.resend(file) }) {
                                Text("Resend")
                            }
                        }
                        TextButton(enabled = !state.busy, onClick = { foldersViewModel.requestRemove(file) }) {
                            Text("Remove")
                        }
                    }
                }
            }
            Text(
                "Files are kept encrypted on the server for all your devices, including ones you add later, and fetched when you open them. If your storage is full, new files reach only your current devices; tap Resend once there is space.",
                style = MaterialTheme.typography.bodySmall,
            )
            Row {
                TextButton(enabled = !state.busy, onClick = foldersViewModel::close) { Text("Back to folders") }
                TextButton(enabled = !state.busy, onClick = { foldersViewModel.requestDelete(current) }) { Text("Delete folder") }
            }
        }
        state.message?.let { message ->
            Text(
                message,
                color = if (state.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
    }

    state.removing?.let { file ->
        ConfirmDialog(
            title = "Remove ${file.path}?",
            text = "It will be removed from this folder on all your devices.",
            confirm = "Remove",
            onConfirm = { foldersViewModel.remove(file) },
            onDismiss = foldersViewModel::cancelRemove,
        )
    }
    state.deleting?.let { folder ->
        ConfirmDialog(
            title = "Delete “${folder.title}”?",
            text = "The folder and its file list will be deleted on all your devices.",
            confirm = "Delete",
            onConfirm = { foldersViewModel.delete(folder) },
            onDismiss = foldersViewModel::cancelDelete,
        )
    }
}
