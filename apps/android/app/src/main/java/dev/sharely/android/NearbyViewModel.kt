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
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.PeerInfo
import uniffi.sharely_ffi.ShareSummary
import java.io.File
import java.security.SecureRandom

sealed interface NearbyTarget {
    data object Own : NearbyTarget
    data class ToContact(val contact: ContactInfo) : NearbyTarget
    data object Anyone : NearbyTarget
}

data class NearbyUiState(
    val picked: Uri? = null,
    val peers: List<PeerInfo> = emptyList(),
    val selectedPeer: String? = null,
    val received: ReceivedFile? = null,
    val hasAccount: Boolean = false,
    val contacts: List<ContactInfo> = emptyList(),
    val target: NearbyTarget? = null,
    val knownOnly: Boolean = true,
    val unknownPeer: ShareSummary? = null,
    val peerName: String = "",
    /** A receive is running in TransferService. */
    val receiving: Boolean = false,
    val busy: Boolean = false,
    val message: String? = null,
    val isError: Boolean = false,
)

data class NearbySnapshot(val hasAccount: Boolean, val contacts: List<ContactInfo>)

/** Keeps nearby transfer and contact operations out of the Compose screen. */
class NearbyRepository(context: Context, private val sharely: Sharely) {
    private val appContext = context.applicationContext

    suspend fun load(): NearbySnapshot = io {
        NearbySnapshot(sharely.client.ownAccount() != null, sharely.client.listContacts())
    }

    fun receiveKnownDevicesOnly() = sharely.receiveKnownDevicesOnly
    fun setReceiveKnownDevicesOnly(enabled: Boolean) { sharely.receiveKnownDevicesOnly = enabled }

    suspend fun discover(context: Context): List<PeerInfo> = io {
        context.withMulticastLock { sharely.client.discoverPeers(750u) }
    }

    suspend fun send(uri: Uri, address: String, target: NearbyTarget): ShareSummary = io {
        val source = appContext.copyToCache(uri)
        try {
            val shareId = ByteArray(16).also(SecureRandom()::nextBytes)
            when (target) {
                NearbyTarget.Own -> sharely.client.sendFileToOwnDevice(source.absolutePath, CHUNK_SIZE, shareId, address)
                is NearbyTarget.ToContact -> sharely.client.sendFileToContact(
                    source.absolutePath, CHUNK_SIZE, shareId, address, target.contact.contactId,
                )
                NearbyTarget.Anyone -> sharely.client.sendFile(source.absolutePath, CHUNK_SIZE, shareId, address)
            }
        } finally {
            source.parentFile?.deleteRecursively()
        }
    }

    suspend fun savePeer(peer: ShareSummary, name: String): ContactInfo = io {
        sharely.client.savePeerAsContact(peer.peerDeviceId, name, true)
    }
}

class NearbyViewModel(private val repository: NearbyRepository) : ViewModel() {
    var state by mutableStateOf(NearbyUiState())
        private set

    init { state = state.copy(knownOnly = repository.receiveKnownDevicesOnly()) }

    fun load() {
        if (state.receiving && !TransferService.isRunning) {
            // It ended while this screen was away, and its result with it.
            failReceive("The receive has ended. See History for how it went.", cancelled = true)
        }
        viewModelScope.launch {
            try {
                val snapshot = repository.load()
                state = state.copy(
                    hasAccount = snapshot.hasAccount,
                    contacts = snapshot.contacts,
                    target = when {
                        snapshot.hasAccount -> NearbyTarget.Own
                        snapshot.contacts.isNotEmpty() -> NearbyTarget.ToContact(snapshot.contacts.first())
                        else -> NearbyTarget.Anyone
                    },
                )
            } catch (error: Exception) { show(error.userMessage(), true) }
        }
    }

    fun setPicked(uri: Uri?) { state = state.copy(picked = uri) }
    fun setPeerName(name: String) { state = state.copy(peerName = name) }
    fun dismissUnknownPeer() { state = state.copy(unknownPeer = null) }
    fun setTarget(target: NearbyTarget) { state = state.copy(target = target) }
    fun setKnownOnly(enabled: Boolean) {
        repository.setReceiveKnownDevicesOnly(enabled)
        state = state.copy(knownOnly = enabled)
    }
    fun show(message: String, error: Boolean = false) {
        state = state.copy(message = message, isError = error)
    }
    fun receive(file: ReceivedFile, summary: ShareSummary) {
        state = state.copy(busy = false, receiving = false, received = file)
        show(outcome(summary, "Received", state.knownOnly))
    }
    /** A cancel the user asked for is shown, but not as a failure. */
    fun failReceive(message: String, cancelled: Boolean = false) {
        state = state.copy(busy = false, receiving = false)
        show(message, !cancelled)
    }
    fun discover(context: Context) = perform("Searching the local network…") {
        val peers = repository.discover(context)
        state = state.copy(peers = peers, selectedPeer = null)
        if (peers.isEmpty()) "No devices found. On the other device, tap Receive and keep Sharely open."
        else "Found ${peers.size} device(s), ${peers.count { it.name != null }} of them yours or a contact's. Choose one below."
    }

    fun startNearbyReceive() {
        state = state.copy(busy = true, receiving = true, message = "Waiting for a sender on the local network…", isError = false)
    }
    fun select(peer: PeerInfo, label: String) {
        val target = when {
            peer.isOwnDevice && state.hasAccount -> NearbyTarget.Own
            peer.contactId != null -> state.contacts.firstOrNull { it.contactId.contentEquals(peer.contactId) }?.let(NearbyTarget::ToContact)
            else -> null
        }
        state = state.copy(selectedPeer = peer.address, target = target ?: state.target)
        show("Selected $label.")
    }
    fun send(uri: Uri, address: String, target: NearbyTarget) = perform("Sending to $address…") {
        val summary = repository.send(uri, address, target)
        state = state.copy(picked = null)
        outcome(summary, "Sent", target != NearbyTarget.Anyone)
    }
    fun saveUnknownPeer() = perform("Saving…") {
        val peer = state.unknownPeer ?: return@perform null
        val contact = repository.savePeer(peer, state.peerName.trim())
        val contacts = repository.load().contacts
        state = state.copy(contacts = contacts, unknownPeer = null)
        "Saved ${contact.name} as a verified contact."
    }

    private fun outcome(summary: ShareSummary, verb: String, checked: Boolean): String {
        val who = summary.peerContactName ?: "the other device"
        if (!checked && summary.peerContactName == null) state = state.copy(unknownPeer = summary, peerName = "")
        return "$verb ${summary.chunkCount} chunks ($who).\nFingerprint: ${summary.peerFingerprint}"
    }

    private fun perform(progress: String, action: suspend () -> String?) {
        if (state.busy) return
        state = state.copy(busy = true, message = progress, isError = false)
        viewModelScope.launch {
            try { state = state.copy(busy = false, message = action(), isError = false) }
            catch (error: Exception) { state = state.copy(busy = false); show(error.userMessage(), true) }
        }
    }

    companion object {
        fun factory(context: Context, sharely: Sharely): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(NearbyViewModel::class.java))
                    return NearbyViewModel(NearbyRepository(context, sharely)) as T
                }
            }
    }
}
