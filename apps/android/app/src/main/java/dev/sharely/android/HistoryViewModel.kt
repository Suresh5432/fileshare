package dev.sharely.android

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.BackgroundSendInfo
import uniffi.sharely_ffi.TransferRecord

data class HistoryUiState(
    val transfers: List<TransferRecord> = emptyList(),
    /** Files on their way to the server while the user does something else. */
    val uploads: List<BackgroundSendInfo> = emptyList(),
    /** What all devices of the account sent and received; null until it is asked for. */
    val everywhere: List<uniffi.sharely_ffi.AccountTransfer>? = null,
    val olderEverywhere: Boolean = false,
    val busy: Boolean = false,
    val message: String? = null,
    val isError: Boolean = false,
)

/** Owns local transfer history and received-file save operations. */
class HistoryRepository(context: Context, private val sharely: Sharely) {
    private val appContext = context.applicationContext

    suspend fun transfers(): List<TransferRecord> = io { sharely.client.transferHistory(HISTORY_LIMIT) }

    suspend fun everywhere(before: Long?) = io { sharely.client.accountHistory(before) }
    suspend fun uploads(): List<BackgroundSendInfo> = io { sharely.client.backgroundSends() }
    suspend fun resumeUploads() = io { sharely.client.resumeBackgroundSends() }
    suspend fun cancelUpload(send: BackgroundSendInfo) = io {
        sharely.client.cancelBackgroundSend(send.shareId)
        sharely.cancelBackgroundWork(send.shareId, send.chunkCount)
    }

    suspend fun forget(id: Long) {
        io { sharely.client.deleteTransfer(id) }
    }

    /** Take these off the list, with the app's own copies of what was received. */
    suspend fun delete(transfers: List<TransferRecord>) = io {
        transfers.forEach { transfer ->
            sharely.client.deleteTransfer(transfer.id)
            if (transfer.direction == uniffi.sharely_ffi.TransferDirection.RECEIVED) transfer.path?.let { java.io.File(it).delete() }
        }
    }

    /** Copies into Downloads, in the folder Sharely. How many are there afterwards. */
    suspend fun saveAll(files: List<java.io.File>): Int = io {
        files.count { file -> runCatching { appContext.addToDownloads(file, mediaTypeOf(file.name)) }.isSuccess }
    }

    suspend fun clear() {
        io { sharely.client.clearTransferHistory() }
    }

    suspend fun saveReceived(file: java.io.File, uri: Uri) {
        io { appContext.copyToUri(file, uri) }
    }

    private companion object {
        /** All the core keeps (`MAX_TRANSFER_HISTORY` in crates/store). */
        const val HISTORY_LIMIT = 500u
    }
}

class HistoryViewModel(private val repository: HistoryRepository) : ViewModel() {
    var state by mutableStateOf(HistoryUiState())
        private set

    fun refresh() = perform(null) {
        val transfers = repository.transfers()
        val uploads = repository.uploads()
        state = state.copy(transfers = transfers, uploads = uploads)
        null
    }

    fun everywhere(older: Boolean = false) = perform("Loading…") {
        val known = state.everywhere.takeIf { older }.orEmpty()
        val page = repository.everywhere(known.lastOrNull()?.id)
        state = state.copy(everywhere = known + page.transfers, olderEverywhere = page.more)
        null
    }

    fun forget(transfer: TransferRecord) = perform(null) {
        repository.forget(transfer.id)
        state = state.copy(transfers = state.transfers.filterNot { it.id == transfer.id })
        null
    }

    fun delete(transfers: List<TransferRecord>) = perform("Deleting…") {
        repository.delete(transfers)
        val gone = transfers.map { it.id }.toSet()
        state = state.copy(transfers = state.transfers.filterNot { it.id in gone })
        if (transfers.size == 1) "Deleted." else "${transfers.size} deleted."
    }

    fun saveAll(files: List<java.io.File>) = perform("Saving…") {
        val saved = repository.saveAll(files)
        when {
            files.isEmpty() -> "Only received files that are still in the app can be saved."
            saved < files.size -> error("$saved of ${files.size} saved in Downloads. The others could not be copied.")
            saved == 1 -> "Saved in Downloads, in the folder Sharely."
            else -> "$saved files saved in Downloads, in the folder Sharely."
        }
    }

    suspend fun watchUploads() {
        while (state.uploads.isNotEmpty()) {
            delay(2_000)
            runCatching { repository.uploads() }.onSuccess { state = state.copy(uploads = it) }
        }
    }

    fun resumeUploads() = perform("Uploading…") {
        repository.resumeUploads()
        val uploads = repository.uploads()
        state = state.copy(uploads = uploads)
        null
    }

    fun cancelUpload(send: BackgroundSendInfo) = perform("Cancelling…") {
        repository.cancelUpload(send)
        val uploads = repository.uploads()
        state = state.copy(uploads = uploads)
        "Cancelled. Nobody gets that file."
    }

    fun clear() = perform("Clearing…") {
        repository.clear()
        state = state.copy(transfers = emptyList())
        "History cleared."
    }

    fun saveReceived(file: java.io.File, uri: Uri) = perform("Saving…") {
        repository.saveReceived(file, uri)
        "Saved."
    }

    private fun perform(progress: String?, action: suspend () -> String?) {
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

    companion object {
        fun factory(context: Context, sharely: Sharely): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(HistoryViewModel::class.java))
                    return HistoryViewModel(HistoryRepository(context, sharely)) as T
                }
            }
    }
}
