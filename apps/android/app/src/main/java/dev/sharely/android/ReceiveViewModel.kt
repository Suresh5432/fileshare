package dev.sharely.android

import android.content.Context
import android.content.Intent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.MailboxEntry
import uniffi.sharely_ffi.ShareSummary

/** A file that came while the Receive screen was open. */
data class Arrived(val file: File, val name: String, val mediaType: String, val from: String, val at: Long, val inDownloads: Boolean)

/** The other end of a transfer nobody vouched for. */
data class Stranger(val deviceId: ByteArray, val fingerprint: String)

data class ReceiveUiState(
    val knownOnly: Boolean = true,
    val arrived: List<Arrived> = emptyList(),
    /** Files that wait on the server. */
    val inbox: List<MailboxEntry> = emptyList(),
    val stranger: Stranger? = null,
    val strangerName: String = "",
    /** A file the user accepted is on its way: from the inbox, or straight from a device. */
    val fetching: Boolean = false,
    val message: String? = null,
    val isError: Boolean = false,
)

/** What arrives, from devices nearby, from the inbox and straight over the internet. */
class ReceiveViewModel(private val context: Context, private val sharely: Sharely) : ViewModel() {
    var state by mutableStateOf(ReceiveUiState(knownOnly = sharely.receiveKnownDevicesOnly))
        private set

    /** Be there for devices nearby. */
    fun listen() {
        if (!TransferService.isWaiting.value) TransferService.start(context, TransferService.OP_NEARBY, state.knownOnly)
    }

    fun setKnownOnly(on: Boolean) {
        sharely.receiveKnownDevicesOnly = on
        state = state.copy(knownOnly = on)
        // The screen starts waiting again, by the new rule.
        TransferService.stopWaiting()
    }

    fun look() = perform {
        if (sharely.serverUrl != null) {
            val waiting = io { if (sharely.client.ownAccount() == null) emptyList() else sharely.client.mailboxInbox() }
            // A synced folder's files open from the folder.
            state = state.copy(inbox = waiting.filter { it.folderTitle == null })
        }
        if (state.fetching && !TransferService.isRunning) state = state.copy(fetching = false)
    }

    fun fetch(entry: MailboxEntry) {
        TransferService.start(context, TransferService.OP_MAILBOX, shareId = entry.shareId)
        state = state.copy(fetching = true, message = null)
    }

    fun accept(request: IncomingRequest) {
        TransferService.start(context, TransferService.OP_INTERNET)
        IncomingFiles.remove(context, request)
        state = state.copy(fetching = true, message = "Connecting to ${request.senderName}…", isError = false)
    }

    fun decline(request: IncomingRequest) = IncomingFiles.remove(context, request)

    fun onTransferResult(intent: Intent) {
        if (intent.action != TransferService.ACTION_RESULT) return
        val operation = intent.getStringExtra(TransferService.EXTRA_OPERATION)
        val nearby = operation == TransferService.OP_NEARBY
        val error = intent.getStringExtra(TransferService.EXTRA_ERROR)
        if (!nearby) state = state.copy(fetching = false)
        if (error != null) {
            // A stop the user asked for is not worth a word.
            val cancelled = intent.getBooleanExtra(TransferService.EXTRA_CANCELLED, false)
            state = state.copy(message = error.takeUnless { cancelled }, isError = true)
            return
        }
        val summary = intent.toShareSummary() ?: return
        val path = intent.getStringExtra(TransferService.EXTRA_FILE) ?: return
        val checked = summary.peerContactName != null || !nearby || state.knownOnly
        val from = summary.peerContactName ?: if (checked) "one of your devices" else "a device nearby"
        state = state.copy(
            arrived = listOf(Arrived(File(path), summary.fileName.ifEmpty { File(path).name }, summary.mediaType, from, System.currentTimeMillis(), intent.getBooleanExtra(TransferService.EXTRA_SAVED, true))) + state.arrived,
            inbox = state.inbox.filterNot { it.shareId.contentEquals(summary.shareId) },
            stranger = if (checked) state.stranger else stranger(summary),
            message = null,
        )
    }

    private fun stranger(summary: ShareSummary) = Stranger(summary.peerDeviceId, summary.peerFingerprint)

    fun setStrangerName(name: String) { state = state.copy(strangerName = name) }
    fun forgetStranger() { state = state.copy(stranger = null, strangerName = "") }

    fun saveStranger() = perform {
        val stranger = state.stranger ?: return@perform
        val contact = io { sharely.client.savePeerAsContact(stranger.deviceId, state.strangerName.trim(), true) }
        state = state.copy(stranger = null, strangerName = "", message = "${contact.name} is in your contacts now.", isError = false)
    }

    private fun perform(action: suspend () -> Unit) {
        viewModelScope.launch {
            try {
                action()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                state = state.copy(message = error.userMessage(), isError = true)
            }
        }
    }

    companion object {
        fun factory(context: Context, sharely: Sharely): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(ReceiveViewModel::class.java))
                    return ReceiveViewModel(context.applicationContext, sharely) as T
                }
            }
    }
}
