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
import uniffi.sharely_ffi.OpenedLink
import uniffi.sharely_ffi.ShareLinkInfo
import java.io.File

data class LinksUiState(
    val picked: Uri? = null,
    val expiresDays: String = "",
    val maxDownloads: String = "",
    val createdUrl: String? = null,
    val links: List<ShareLinkInfo> = emptyList(),
    val deleting: ShareLinkInfo? = null,
    val openUrl: String = "",
    val opened: OpenedLink? = null,
    /** Whether it could not be put in Downloads. */
    val unsaved: Boolean = false,
    val busy: Boolean = false,
    val message: String? = null,
    val isError: Boolean = false,
)

/** Keeps link-client access and cache-file work out of the Compose screen. */
class LinksRepository(context: Context, private val sharely: Sharely) {
    private val appContext = context.applicationContext

    fun serverConfigured() = sharely.serverUrl != null

    suspend fun links(): List<ShareLinkInfo> = io { sharely.client.listShareLinks() }

    suspend fun create(uri: Uri, expiresDays: UInt?, maxDownloads: UInt?): Pair<String, List<ShareLinkInfo>> = io {
        val source = appContext.copyToCache(uri)
        try {
            val link = sharely.client.createShareLink(
                source.absolutePath,
                CHUNK_SIZE,
                expiresDays,
                maxDownloads,
                File(appContext.cacheDir, "link-work").absolutePath,
            )
            checkNotNull(link.url) to sharely.client.listShareLinks()
        } finally {
            source.parentFile?.deleteRecursively()
        }
    }

    suspend fun open(url: String): OpenedLink = io {
        // Kept in the app too, where Files shows it.
        sharely.client.openShareLink(url, File(appContext.filesDir, "received").absolutePath)
    }

    /** Whether it is in Downloads now. */
    suspend fun keep(opened: OpenedLink): Boolean = io {
        val file = File(opened.path)
        android.os.Build.VERSION.SDK_INT >= 29 && runCatching { appContext.addToDownloads(file, mediaTypeOf(file.name)) }.isSuccess
    }

    suspend fun delete(linkId: ByteArray) {
        io { sharely.client.deleteShareLink(linkId) }
    }

    suspend fun save(opened: OpenedLink, uri: Uri) {
        io {
            val file = File(opened.path)
            appContext.copyToUri(file, uri)
        }
    }
}

class LinksViewModel(private val repository: LinksRepository) : ViewModel() {
    var state by mutableStateOf(LinksUiState())
        private set

    fun setPicked(uri: Uri?) { state = state.copy(picked = uri) }
    fun setExpiresDays(value: String) { state = state.copy(expiresDays = value) }
    fun setMaxDownloads(value: String) { state = state.copy(maxDownloads = value) }
    fun setOpenUrl(value: String) { state = state.copy(openUrl = value) }
    fun showMessage(message: String) { state = state.copy(message = message, isError = false) }
    fun dismissCreatedLink() { state = state.copy(createdUrl = null) }
    fun requestDelete(link: ShareLinkInfo) { state = state.copy(deleting = link) }
    fun cancelDelete() { state = state.copy(deleting = null) }

    fun refresh() {
        if (!repository.serverConfigured()) return
        perform("Loading links…") {
            val links = repository.links()
            state = state.copy(links = links)
            null
        }
    }

    fun createLink() {
        val uri = state.picked ?: return
        val expiresDays = state.expiresDays.toUIntOrNull()
        val maxDownloads = state.maxDownloads.toUIntOrNull()
        perform("Encrypting and uploading…") {
            val (url, links) = repository.create(uri, expiresDays, maxDownloads)
            state = state.copy(createdUrl = url, picked = null, links = links)
            "Link ready. Anyone with it can download the file until it expires."
        }
    }

    fun openLink() {
        val url = state.openUrl.trim()
        if (url.isBlank()) return
        perform("Downloading and decrypting…") {
            val opened = repository.open(url)
            val saved = repository.keep(opened)
            state = state.copy(opened = opened, unsaved = !saved, openUrl = "")
            "${opened.fileName} (${formatBytes(opened.sizeBytes)}) is " + if (saved) "saved in Downloads, in the folder Sharely." else "here. Save it to keep it outside the app."
        }
    }

    fun saveOpened(opened: OpenedLink, uri: Uri) = perform("Saving…") {
        repository.save(opened, uri)
        state = state.copy(unsaved = false)
        "Saved."
    }

    fun deleteLink(link: ShareLinkInfo) = perform("Deleting…") {
        repository.delete(link.linkId)
        state = state.copy(
            links = state.links.filterNot { it.linkId.contentEquals(link.linkId) },
            deleting = null,
        )
        "Link deleted."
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
                    require(modelClass.isAssignableFrom(LinksViewModel::class.java))
                    return LinksViewModel(LinksRepository(context, sharely)) as T
                }
            }
    }
}
