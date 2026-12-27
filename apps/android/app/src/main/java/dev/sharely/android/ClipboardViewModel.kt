package dev.sharely.android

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
import uniffi.sharely_ffi.ClipboardClip

data class ClipboardUiState(
    val enabled: Boolean? = null,
    val pendingText: String? = null,
    val lastReceivedText: String? = null,
    val receivedSeq: ULong? = null,
    val busy: Boolean = false,
    val message: String? = null,
    val isError: Boolean = false,
)

/** Owns clipboard sync operations; platform clipboard reads and writes stay in the UI. */
class ClipboardRepository(private val sharely: Sharely) {
    suspend fun enabled(): Boolean = io { sharely.client.clipboardSyncEnabled() }

    suspend fun setEnabled(enabled: Boolean) {
        io {
            sharely.client.setClipboardSync(enabled)
            if (!enabled && sharely.serverUrl != null) sharely.client.clearServerClipboard()
        }
    }

    suspend fun send(text: String) {
        io { sharely.client.sendClipboard("text/plain", text.toByteArray(Charsets.UTF_8)) }
    }

    suspend fun receive(): ClipboardClip? = io { sharely.client.receiveClipboard(20uL) }
}

class ClipboardViewModel(private val repository: ClipboardRepository) : ViewModel() {
    var state by mutableStateOf(ClipboardUiState())
        private set

    suspend fun load() {
        try {
            val enabled = repository.enabled()
            state = state.copy(enabled = enabled)
        } catch (error: Exception) {
            state = state.copy(enabled = false, message = error.userMessage(), isError = true)
        }
    }

    suspend fun receiveWhileVisible() {
        while (currentCoroutineContext().isActive) {
            try {
                val clip = repository.receive()
                if (clip != null && clip.mime.startsWith("text/")) {
                    state = state.copy(
                        pendingText = clip.data.toString(Charsets.UTF_8),
                        lastReceivedText = clip.data.toString(Charsets.UTF_8),
                        receivedSeq = clip.seq,
                    )
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                state = state.copy(message = error.userMessage(), isError = true)
                delay(10_000)
            }
        }
    }

    fun setEnabled(enabled: Boolean) = perform(if (enabled) "Turning on…" else "Turning off…") {
        repository.setEnabled(enabled)
        state = state.copy(enabled = enabled)
        if (enabled) "On. Keep this screen open to receive." else "Off."
    }

    fun send(text: String) = perform("Sending…") {
        repository.send(text)
        "Sent to your other devices."
    }

    fun showMessage(message: String, error: Boolean) {
        state = state.copy(message = message, isError = error)
    }

    fun consumeReceived() {
        state = state.copy(pendingText = null, receivedSeq = null)
    }

    private fun perform(progress: String, action: suspend () -> String) {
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
        fun factory(sharely: Sharely): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(ClipboardViewModel::class.java))
                    return ClipboardViewModel(ClipboardRepository(sharely)) as T
                }
            }
    }
}
