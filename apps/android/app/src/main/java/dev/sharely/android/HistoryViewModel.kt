package dev.sharely.android

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.TransferRecord

data class HistoryUiState(
    val transfers: List<TransferRecord> = emptyList(),
    val busy: Boolean = false,
    val message: String? = null,
    val isError: Boolean = false,
)

/** Owns local transfer history and received-file save operations. */
class HistoryRepository(context: Context, private val sharely: Sharely) {
    private val appContext = context.applicationContext

    suspend fun transfers(): List<TransferRecord> = io { sharely.client.transferHistory(HISTORY_LIMIT) }

    suspend fun forget(id: Long) {
        io { sharely.client.deleteTransfer(id) }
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

    fun refresh() = perform("Loading…") {
        state = state.copy(transfers = repository.transfers())
        null
    }

    fun forget(transfer: TransferRecord) = perform("Forgetting…") {
        repository.forget(transfer.id)
        state = state.copy(transfers = state.transfers.filterNot { it.id == transfer.id })
        null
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
