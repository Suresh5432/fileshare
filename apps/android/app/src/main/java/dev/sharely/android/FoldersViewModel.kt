package dev.sharely.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.DocumentKind
import uniffi.sharely_ffi.DocumentSummary
import uniffi.sharely_ffi.FolderFile
import java.io.File

data class FoldersUiState(
    val folders: List<DocumentSummary> = emptyList(),
    val newTitle: String = "",
    val current: DocumentSummary? = null,
    val files: List<FolderFile> = emptyList(),
    val subfolder: String = "",
    val linkedDirectory: Uri? = null,
    val fileToSave: ReceivedFile? = null,
    val fileToOpen: ReceivedFile? = null,
    val removing: FolderFile? = null,
    val deleting: DocumentSummary? = null,
    val busy: Boolean = false,
    val message: String? = null,
    val isError: Boolean = false,
)

/** Owns synced-folder operations, local file copying and directory-worker lifecycle. */
class FoldersRepository(context: Context, private val sharely: Sharely) {
    private val appContext = context.applicationContext
    private val bodies = File(appContext.filesDir, "folder-files").absolutePath

    fun serverConfigured() = sharely.serverUrl != null

    suspend fun listFolders(): List<DocumentSummary> = io {
        sharely.client.listDocuments().filter { it.kind == DocumentKind.FOLDER }
    }

    suspend fun listFiles(docId: ByteArray): List<FolderFile> =
        io { sharely.client.folderFiles(docId).sortedBy { it.path } }

    fun directoryTree(docId: ByteArray): Uri? = sharely.directorySyncTree(docId)

    fun isAvailable(file: FolderFile): Boolean = File(bodies, file.contentHash.toHex()).isFile

    suspend fun sync(waitSeconds: ULong) = io { sharely.client.syncDocuments(waitSeconds) }

    suspend fun create(title: String) {
        io {
            sharely.client.createFolder(title)
            syncNow()
        }
    }

    suspend fun addFile(docId: ByteArray, uri: Uri, prefix: String): FolderFile = io {
        val source = appContext.copyToCache(uri)
        try {
            syncNow()
            val path = if (prefix.isEmpty()) source.name else "$prefix/${source.name}"
            sharely.client.addFolderFile(docId, source.absolutePath, path, bodies, CHUNK_SIZE)
                .also { syncNow() }
        } finally {
            source.parentFile?.deleteRecursively()
        }
    }

    /** The file's body, which is stored under its hash, with its own name and type. */
    suspend fun fetch(docId: ByteArray, filePath: String): ReceivedFile = io {
        val name = filePath.substringAfterLast('/')
        ReceivedFile(File(sharely.client.fetchFolderFile(docId, filePath, bodies)), mediaTypeOf(name), name)
    }

    suspend fun resend(docId: ByteArray, filePath: String) {
        io {
            syncNow()
            sharely.client.resendFolderFile(docId, filePath, bodies, CHUNK_SIZE)
            syncNow()
        }
    }

    suspend fun remove(docId: ByteArray, filePath: String) {
        io {
            syncNow()
            sharely.client.removeFolderFiles(docId, listOf(filePath))
            syncNow()
        }
    }

    suspend fun delete(folder: DocumentSummary) {
        io {
            val tree = sharely.directorySyncTree(folder.docId)
            if (tree != null) runCatching {
                appContext.contentResolver.releasePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            DirectorySyncWorker.disable(appContext, folder.docId)
            sharely.setDirectorySyncTree(folder.docId, null)
            File(appContext.filesDir, "folder-directory-state/${folder.docId.toHex()}").deleteRecursively()
            sharely.client.deleteDocument(folder.docId)
            syncNow()
        }
    }

    suspend fun linkDirectory(docId: ByteArray, tree: Uri) = io {
        appContext.contentResolver.takePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        val previous = sharely.directorySyncTree(docId)
        if (previous != null && previous != tree) runCatching {
            appContext.contentResolver.releasePersistableUriPermission(previous, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        sharely.setDirectorySyncTree(docId, tree)
        DirectorySyncWorker.enable(appContext, tree, docId)
    }

    suspend fun stopDirectorySync(docId: ByteArray) = io {
        val tree = sharely.directorySyncTree(docId)
        if (tree != null) runCatching {
            appContext.contentResolver.releasePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        DirectorySyncWorker.disable(appContext, docId)
        sharely.setDirectorySyncTree(docId, null)
    }

    suspend fun save(file: ReceivedFile, uri: Uri) {
        io { appContext.copyToUri(file.file, uri) }
    }

    private fun syncNow() {
        if (sharely.serverUrl != null) sharely.client.syncDocuments(0uL)
    }
}

class FoldersViewModel(private val repository: FoldersRepository) : ViewModel() {
    var state by mutableStateOf(FoldersUiState())
        private set

    suspend fun syncWhileVisible() {
        try {
            reload()
        } catch (error: Exception) {
            show(error.userMessage(), error = true)
        }
        while (currentCoroutineContext().isActive && repository.serverConfigured()) {
            try {
                val report = repository.sync(20uL)
                if (report.changedDocIds.isNotEmpty()) reload()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                show(error.userMessage(), error = true)
                delay(10_000)
            }
        }
    }

    fun setNewTitle(value: String) { state = state.copy(newTitle = value) }
    fun setSubfolder(value: String) { state = state.copy(subfolder = value) }
    fun requestRemove(file: FolderFile) { state = state.copy(removing = file) }
    fun cancelRemove() { state = state.copy(removing = null) }
    fun requestDelete(folder: DocumentSummary) { state = state.copy(deleting = folder) }
    fun cancelDelete() { state = state.copy(deleting = null) }

    fun open(folder: DocumentSummary) = perform("Opening…") {
        val tree = repository.directoryTree(folder.docId)
        state = state.copy(current = folder, subfolder = "", linkedDirectory = tree)
        reload()
        null
    }

    fun close() { state = state.copy(current = null, files = emptyList(), linkedDirectory = null) }

    fun create() = perform("Creating…") {
        repository.create(state.newTitle.trim())
        state = state.copy(newTitle = "")
        reload()
        null
    }

    fun addFile(uri: Uri) {
        val folder = state.current ?: return
        val prefix = state.subfolder.trim().trim('/')
        perform("Encrypting and uploading…") {
            val file = repository.addFile(folder.docId, uri, prefix)
            reload()
            when {
                file.keptOnServer -> "Added ${file.path}."
                file.shareId == null -> "Added ${file.path}, but your storage is full: free some space, then tap Resend."
                else -> "Added ${file.path}. Your storage is full, so only your current devices get it."
            }
        }
    }

    fun openFile(file: FolderFile) {
        val folder = state.current ?: return
        perform(if (repository.isAvailable(file)) "Opening…" else "Downloading and decrypting…") {
            val fileToOpen = repository.fetch(folder.docId, file.path)
            state = state.copy(fileToOpen = fileToOpen)
            null
        }
    }

    /** The screen handed the file to another app, or could not and says why. */
    fun opened(problem: String? = null) {
        state = state.copy(fileToOpen = null)
        if (problem != null) show(problem, error = true)
    }

    fun saveCopy(file: FolderFile) {
        val folder = state.current ?: return
        perform(if (repository.isAvailable(file)) "Opening…" else "Downloading and decrypting…") {
            val fileToSave = repository.fetch(folder.docId, file.path)
            state = state.copy(fileToSave = fileToSave)
            null
        }
    }

    fun saveTo(file: ReceivedFile, uri: Uri) = perform("Saving…") {
        state = state.copy(fileToSave = null)
        repository.save(file, uri)
        "Saved."
    }

    fun cancelSave() { state = state.copy(fileToSave = null) }

    fun resend(file: FolderFile) {
        val folder = state.current ?: return
        perform("Uploading…") {
            repository.resend(folder.docId, file.path)
            reload()
            "Uploaded again for your devices."
        }
    }

    fun remove(file: FolderFile) {
        val folder = state.current ?: return
        perform("Removing…") {
            repository.remove(folder.docId, file.path)
            state = state.copy(removing = null)
            reload()
            "Removed."
        }
    }

    fun linkDirectory(tree: Uri) {
        val folder = state.current ?: return
        perform("Linking directory…") {
            repository.linkDirectory(folder.docId, tree)
            state = state.copy(linkedDirectory = tree)
            "Directory linked. New and changed files will sync in the background."
        }
    }

    fun stopDirectorySync() {
        val folder = state.current ?: return
        perform("Stopping directory sync…") {
            repository.stopDirectorySync(folder.docId)
            state = state.copy(linkedDirectory = null)
            "Directory sync stopped."
        }
    }

    fun delete(folder: DocumentSummary) = perform("Deleting…") {
        repository.delete(folder)
        state = state.copy(current = null, files = emptyList(), linkedDirectory = null, deleting = null)
        reload()
        "Deleted."
    }

    private suspend fun reload() {
        val folders = repository.listFolders()
        val current = state.current
        val files = if (current == null) emptyList() else repository.listFiles(current.docId)
        state = state.copy(folders = folders, files = files)
    }

    fun isAvailable(file: FolderFile): Boolean = repository.isAvailable(file)

    private fun perform(progress: String, action: suspend () -> String?) {
        if (state.busy) return
        state = state.copy(busy = true, message = progress, isError = false)
        viewModelScope.launch {
            try {
                val message = action()
                state = state.copy(busy = false, message = message, isError = false)
            } catch (error: Exception) {
                state = state.copy(busy = false, message = error.userMessage(), isError = true)
            }
        }
    }

    private fun show(message: String, error: Boolean) {
        state = state.copy(message = message, isError = error)
    }

    companion object {
        fun factory(context: Context, sharely: Sharely): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(FoldersViewModel::class.java))
                    return FoldersViewModel(FoldersRepository(context, sharely)) as T
                }
            }
    }
}
