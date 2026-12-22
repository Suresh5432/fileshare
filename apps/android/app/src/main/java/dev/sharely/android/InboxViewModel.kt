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
import kotlinx.coroutines.delay
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.BackgroundSendInfo
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.MailboxEntry
import uniffi.sharely_ffi.MailboxSendInfo
import uniffi.sharely_ffi.RecipientGroupInfo
import java.io.File

data class InboxUiState(
    val picked: Uri? = null,
    val contacts: List<ContactInfo> = emptyList(),
    val groups: List<RecipientGroupInfo> = emptyList(),
    val inbox: List<MailboxEntry> = emptyList(),
    val backgroundSends: List<BackgroundSendInfo> = emptyList(),
    val canceling: BackgroundSendInfo? = null,
    val received: ReceivedFile? = null,
    val pendingShareId: ByteArray? = null,
    /** A receive is running in TransferService. */
    val receiving: Boolean = false,
    val busy: Boolean = false,
    val message: String? = null,
    val isError: Boolean = false,
)

/** Owns mailbox access, file staging, transfers and their background-upload controls. */
class InboxRepository(context: Context, private val sharely: Sharely) {
    private val appContext = context.applicationContext

    suspend fun loadContacts(): List<ContactInfo> = io { sharely.client.listContacts() }
    suspend fun loadGroups(): List<RecipientGroupInfo> = io { sharely.client.listRecipientGroups() }
    suspend fun backgroundSends(): List<BackgroundSendInfo> = io { sharely.client.backgroundSends() }

    suspend fun inbox(): Pair<List<MailboxEntry>, Int> = io {
        val all = sharely.client.mailboxInbox()
        val entries = all.filter { it.folderTitle == null }
        entries to (all.size - entries.size)
    }

    suspend fun sendToOwn(uri: Uri): MailboxSendInfo = withSource(uri) { source ->
        io { sharely.client.sendToOwnDevicesViaMailbox(source.absolutePath, CHUNK_SIZE) }
    }

    suspend fun sendToGroup(uri: Uri, group: RecipientGroupInfo): MailboxSendInfo = withSource(uri) { source ->
        io { sharely.client.sendToGroupViaMailbox(source.absolutePath, CHUNK_SIZE, group.groupId) }
    }

    suspend fun sendToContactInBackground(uri: Uri, contact: ContactInfo?): BackgroundSendInfo = withSource(uri) { source ->
        val staging = File(appContext.filesDir, "mailbox-staging")
        check(staging.isDirectory || staging.mkdirs()) { "Could not create the upload staging folder." }
        io {
            if (contact == null) {
                sharely.client.sendToOwnDevicesInBackground(source.absolutePath, CHUNK_SIZE, staging.absolutePath)
            } else {
                sharely.client.sendToContactInBackground(source.absolutePath, CHUNK_SIZE, contact.contactId, staging.absolutePath)
            }
        }
    }

    suspend fun resumeBackgroundSends() {
        io { sharely.client.resumeBackgroundSends() }
    }

    suspend fun retryBackgroundSend(send: BackgroundSendInfo): BackgroundSendInfo =
        io { sharely.client.retryBackgroundSend(send.shareId) }

    suspend fun cancelBackgroundSend(send: BackgroundSendInfo) {
        io {
            sharely.client.cancelBackgroundSend(send.shareId)
            sharely.cancelBackgroundWork(send.shareId, send.chunkCount)
        }
    }

    fun startReceive(shareId: ByteArray) {
        TransferService.start(appContext, TransferService.OP_MAILBOX, shareId = shareId)
    }

    suspend fun save(file: ReceivedFile, uri: Uri) {
        io { appContext.copyToUri(file.file, uri) }
    }

    private suspend fun <T> withSource(uri: Uri, action: suspend (File) -> T): T {
        val source = appContext.copyToCache(uri)
        return try {
            action(source)
        } finally {
            source.parentFile?.deleteRecursively()
        }
    }
}

class InboxViewModel(private val repository: InboxRepository) : ViewModel() {
    var state by mutableStateOf(InboxUiState())
        private set

    suspend fun load() {
        try {
            val contacts = repository.loadContacts()
            val groups = repository.loadGroups()
            val backgroundSends = repository.backgroundSends()
            state = state.copy(contacts = contacts, groups = groups, backgroundSends = backgroundSends)
            refresh()
        } catch (error: Exception) {
            show(error.userMessage(), true)
        }
    }

    suspend fun pollBackgroundSends() {
        while (currentCoroutineContext().isActive && state.backgroundSends.isNotEmpty()) {
            delay(2_000)
            runCatching { repository.backgroundSends() }
                .onSuccess { state = state.copy(backgroundSends = it) }
        }
    }

    fun setPicked(uri: Uri?) {
        state = state.copy(picked = uri, message = uri?.let { "File chosen." }, isError = false)
    }

    fun sendToOwn() {
        val uri = state.picked ?: return
        perform("Encrypting and queueing for your devices…") {
            val info = repository.sendToContactInBackground(uri, null)
            state = state.copy(picked = null, backgroundSends = repository.backgroundSends())
            "Queued ${formatBytes(info.sizeBytes)} for your devices (${info.recipientDevices} device(s)). Upload continues in the background."
        }
    }

    fun sendToContact(contact: ContactInfo) {
        val uri = state.picked ?: return
        perform("Encrypting and queueing for ${contact.name}…") {
            val info = repository.sendToContactInBackground(uri, contact)
            state = state.copy(picked = null, backgroundSends = repository.backgroundSends())
            "Queued ${formatBytes(info.sizeBytes)} for ${contact.name} (${info.recipientDevices} device(s)). Upload continues in the background."
        }
    }

    fun sendToGroup(group: RecipientGroupInfo) {
        val uri = state.picked ?: return
        perform("Encrypting and uploading…") {
            val info = repository.sendToGroup(uri, group)
            state = state.copy(picked = null)
            "Sent ${formatBytes(info.sizeBytes)} to ${group.name} (${info.recipientDevices} device(s))."
        }
    }

    fun refresh() = perform("Checking the inbox…") {
        val (entries, folderCount) = repository.inbox()
        state = state.copy(inbox = entries)
        when {
            entries.isNotEmpty() -> null
            folderCount > 0 -> "Nothing waiting here. $folderCount folder file(s) can be opened from Folders."
            else -> "Nothing waiting."
        }
    }

    fun resumeUploads() = perform("Resuming uploads…") {
        repository.resumeBackgroundSends()
        state = state.copy(backgroundSends = repository.backgroundSends())
        "Pending uploads were queued again."
    }

    fun retryUpload(send: BackgroundSendInfo) = perform("Retrying the upload…") {
        val retried = repository.retryBackgroundSend(send)
        state = state.copy(backgroundSends = repository.backgroundSends())
        // Still unfinished with a reason: the server refused it or was not reached.
        retried.error?.let { error(it) }
        "The upload was queued again."
    }

    fun requestCancel(send: BackgroundSendInfo) { state = state.copy(canceling = send) }
    fun cancelCancel() { state = state.copy(canceling = null) }

    fun cancelUpload(send: BackgroundSendInfo) = perform("Cancelling upload…") {
        repository.cancelBackgroundSend(send)
        state = state.copy(canceling = null, backgroundSends = repository.backgroundSends())
        "Upload cancelled."
    }

    fun requestReceive(shareId: ByteArray) { state = state.copy(pendingShareId = shareId) }

    fun onNotificationPermission(granted: Boolean) {
        val shareId = state.pendingShareId ?: return
        state = state.copy(pendingShareId = null)
        if (granted) startReceive(shareId)
        else show("Allow notifications so Sharely can show transfer progress while receiving.", true)
    }

    fun startReceive(shareId: ByteArray) {
        repository.startReceive(shareId)
        state = state.copy(busy = true, receiving = true, message = "Downloading and decrypting…", isError = false)
    }

    fun onTransferResult(intent: Intent) {
        if (intent.action != TransferService.ACTION_RESULT) return
        val error = intent.getStringExtra(TransferService.EXTRA_ERROR)
        if (error != null) {
            // A cancel the user asked for is not a failure.
            val cancelled = intent.getBooleanExtra(TransferService.EXTRA_CANCELLED, false)
            state = state.copy(busy = false, receiving = false, message = error, isError = !cancelled)
            return
        }
        val filePath = intent.getStringExtra(TransferService.EXTRA_FILE)
        val mediaType = intent.getStringExtra(TransferService.EXTRA_MEDIA_TYPE) ?: "application/octet-stream"
        val id = intent.getByteArrayExtra(TransferService.EXTRA_SHARE_ID)
        state = state.copy(
            busy = false,
            receiving = false,
            received = filePath?.let { ReceivedFile(File(it), mediaType) } ?: state.received,
            inbox = if (id == null) state.inbox else state.inbox.filterNot { it.shareId.contentEquals(id) },
            message = if (id == null) null else "Received. Save it somewhere to open it.",
            isError = false,
        )
    }

    fun saveReceived(file: ReceivedFile, uri: Uri) = perform("Saving…") {
        repository.save(file, uri)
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

    private fun show(message: String, error: Boolean) {
        state = state.copy(message = message, isError = error)
    }

    companion object {
        fun factory(context: Context, sharely: Sharely): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(InboxViewModel::class.java))
                    return InboxViewModel(InboxRepository(context, sharely)) as T
                }
            }
    }
}
