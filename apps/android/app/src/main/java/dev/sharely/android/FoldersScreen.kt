package dev.sharely.android

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import uniffi.sharely_ffi.DocumentKind
import uniffi.sharely_ffi.DocumentSummary
import uniffi.sharely_ffi.FolderFile
import java.io.File

/**
 * Folders of files kept on all of the account's devices. The list syncs as a
 * document; each file's contents travel through the mailbox and are fetched
 * when opened.
 */
@Composable
fun FoldersScreen(sharely: Sharely) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    val bodies = remember { File(context.filesDir, "folder-files").absolutePath }
    var folders by remember { mutableStateOf<List<DocumentSummary>>(emptyList()) }
    var newTitle by remember { mutableStateOf("") }
    var open by remember { mutableStateOf<DocumentSummary?>(null) }
    var files by remember { mutableStateOf<List<FolderFile>>(emptyList()) }
    var subfolder by remember { mutableStateOf("") }
    var linkedDirectory by remember { mutableStateOf<Uri?>(null) }
    var toSave by remember { mutableStateOf<File?>(null) }
    var removing by remember { mutableStateOf<FolderFile?>(null) }
    var deleting by remember { mutableStateOf<DocumentSummary?>(null) }

    suspend fun reload() {
        folders = io { sharely.client.listDocuments() }.filter { it.kind == DocumentKind.FOLDER }
        val current = open
        files = if (current == null) emptyList() else io { sharely.client.folderFiles(current.docId) }.sortedBy { it.path }
    }

    /** Pick up other devices' edits first, so this one does not undo them. */
    fun syncNow() {
        if (sharely.serverUrl != null) sharely.client.syncDocuments(0uL)
    }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val folder = open ?: return@rememberLauncherForActivityResult
        if (uri == null) return@rememberLauncherForActivityResult
        val prefix = subfolder.trim().trim('/')
        scope.perform(state, "Encrypting and uploading…") {
            val file = io {
                val source = context.copyToCache(uri)
                try {
                    syncNow()
                    val path = if (prefix.isEmpty()) source.name else "$prefix/${source.name}"
                    sharely.client.addFolderFile(folder.docId, source.absolutePath, path, bodies, CHUNK_SIZE)
                        .also { syncNow() }
                } finally {
                    source.parentFile?.deleteRecursively()
                }
            }
            reload()
            when {
                file.keptOnServer -> "Added ${file.path}."
                file.shareId == null ->
                    "Added ${file.path}, but your storage is full: free some space, then tap Resend."
                else -> "Added ${file.path}. Your storage is full, so only your current devices get it."
            }
        }
    }
    val directoryPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        val folder = open ?: return@rememberLauncherForActivityResult
        if (uri == null) return@rememberLauncherForActivityResult
        try {
            context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            val previous = sharely.directorySyncTree(folder.docId)
            if (previous != null && previous != uri) {
                runCatching {
                    context.contentResolver.releasePersistableUriPermission(previous, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
            }
            linkedDirectory = uri
            sharely.setDirectorySyncTree(folder.docId, uri)
            DirectorySyncWorker.enable(context, uri, folder.docId)
            state.show("Directory linked. New and changed files will sync in the background.")
        } catch (error: Exception) {
            state.show("Could not keep access to that directory: ${error.userMessage()}", error = true)
        }
    }
    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        val file = toSave ?: return@rememberLauncherForActivityResult
        if (uri != null) {
            scope.perform(state, "Saving…") {
                io { context.copyToUri(file, uri) }
                "Saved."
            }
        }
    }

    LaunchedEffect(Unit) {
        runCatching { reload() }
        while (isActive && sharely.serverUrl != null) {
            try {
                val report = io { sharely.client.syncDocuments(20uL) }
                if (report.changedDocIds.isNotEmpty()) reload()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                state.show(error.userMessage(), error = true)
                delay(10_000)
            }
        }
    }

    ScreenColumn {
        val current = open
        if (current == null) {
            SectionTitle("Folders")
            Row {
                OutlinedTextField(
                    value = newTitle,
                    onValueChange = { newTitle = it },
                    label = { Text("New folder name") },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
                TextButton(enabled = !state.busy && newTitle.isNotBlank(), onClick = {
                    scope.perform(state, "Creating…") {
                        io {
                            sharely.client.createFolder(newTitle.trim())
                            syncNow()
                        }
                        newTitle = ""
                        reload()
                        null
                    }
                }) { Text("Create") }
            }
            if (folders.isEmpty()) Text("No folders yet.", style = MaterialTheme.typography.bodySmall)
            folders.forEach { folder ->
                OutlinedButton(
                    onClick = {
                        open = folder
                        subfolder = ""
                        linkedDirectory = sharely.directorySyncTree(folder.docId)
                        scope.perform(state, "Opening…") {
                            reload()
                            null
                        }
                    },
                    enabled = !state.busy,
                    modifier = Modifier.fillMaxWidth(),
                ) { Text(folder.title.ifBlank { "Untitled" }) }
            }
        } else {
            SectionTitle(current.title.ifBlank { "Untitled" })
            OutlinedTextField(
                value = subfolder,
                onValueChange = { subfolder = it },
                label = { Text("Put new files in (optional), e.g. 2026/trip") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            if (linkedDirectory == null) {
                OutlinedButton(enabled = !state.busy, onClick = { directoryPicker.launch(null) }) {
                    Text("Sync a directory")
                }
            } else {
                InfoCard {
                    Text("Background directory sync is on.", style = MaterialTheme.typography.titleSmall)
                    Text("New and changed files upload periodically, at least every 15 minutes when Android allows background work. Removing a local file does not delete its synced copy.", style = MaterialTheme.typography.bodySmall)
                    TextButton(enabled = !state.busy, onClick = {
                        val tree = linkedDirectory
                        if (tree != null) runCatching {
                            context.contentResolver.releasePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        }
                        DirectorySyncWorker.disable(context, current.docId)
                        sharely.setDirectorySyncTree(current.docId, null)
                        linkedDirectory = null
                    }) { Text("Stop directory sync") }
                }
            }
            WideButton("Add file", enabled = !state.busy) { picker.launch(arrayOf("*/*")) }
            if (files.isEmpty()) Text("This folder is empty.", style = MaterialTheme.typography.bodySmall)
            files.forEach { file ->
                InfoCard {
                    Text(file.path, style = MaterialTheme.typography.titleSmall)
                    val here = File(bodies, file.contentHash.toHex()).exists()
                    Text(
                        formatBytes(file.size) + if (here) " · on this device" else "",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Row {
                        TextButton(enabled = !state.busy, onClick = {
                            scope.perform(state, if (here) "Opening…" else "Downloading and decrypting…") {
                                val path = io { sharely.client.fetchFolderFile(current.docId, file.path, bodies) }
                                toSave = File(path)
                                saver.launch(file.path.substringAfterLast('/'))
                                null
                            }
                        }) { Text("Save a copy") }
                        if (here) {
                            TextButton(enabled = !state.busy, onClick = {
                                scope.perform(state, "Uploading…") {
                                    io {
                                        syncNow()
                                        sharely.client.resendFolderFile(current.docId, file.path, bodies, CHUNK_SIZE)
                                        syncNow()
                                    }
                                    reload()
                                    "Uploaded again for your devices."
                                }
                            }) { Text("Resend") }
                        }
                        TextButton(enabled = !state.busy, onClick = { removing = file }) { Text("Remove") }
                    }
                }
            }
            Text(
                "Files are kept encrypted on the server for all your devices, including ones you add later, and fetched when you open them. If your storage is full, new files reach only your current devices; tap Resend once there is space.",
                style = MaterialTheme.typography.bodySmall,
            )
            Row {
                TextButton(enabled = !state.busy, onClick = {
                    open = null
                    linkedDirectory = null
                    files = emptyList()
                }) { Text("Back to folders") }
                TextButton(enabled = !state.busy, onClick = { deleting = current }) { Text("Delete folder") }
            }
        }
        StatusLine(state)
    }

    removing?.let { file ->
        val folder = open
        ConfirmDialog(
            title = "Remove ${file.path}?",
            text = "It will be removed from this folder on all your devices.",
            confirm = "Remove",
            onConfirm = {
                if (folder != null) {
                    scope.perform(state, "Removing…") {
                        io {
                            syncNow()
                            sharely.client.removeFolderFiles(folder.docId, listOf(file.path))
                            syncNow()
                        }
                        reload()
                        "Removed."
                    }
                }
            },
            onDismiss = { removing = null },
        )
    }
    deleting?.let { folder ->
        ConfirmDialog(
            title = "Delete “${folder.title}”?",
            text = "The folder and its file list will be deleted on all your devices.",
            confirm = "Delete",
            onConfirm = {
                scope.perform(state, "Deleting…") {
                    val tree = sharely.directorySyncTree(folder.docId)
                    if (tree != null) runCatching {
                        context.contentResolver.releasePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    }
                    DirectorySyncWorker.disable(context, folder.docId)
                    sharely.setDirectorySyncTree(folder.docId, null)
                    File(context.filesDir, "folder-directory-state/${folder.docId.toHex()}").deleteRecursively()
                    io {
                        sharely.client.deleteDocument(folder.docId)
                        syncNow()
                    }
                    open = null
                    reload()
                    "Deleted."
                }
            },
            onDismiss = { deleting = null },
        )
    }
}
