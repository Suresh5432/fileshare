package dev.sharely.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.RecipientGroupInfo

data class PeopleUiState(
    val accountId: String? = null,
    val deviceKey: String = "",
    val fingerprint: String = "",
    val contacts: List<ContactInfo> = emptyList(),
    val groups: List<RecipientGroupInfo> = emptyList(),
    val newName: String = "",
    val newCode: String = "",
    val newVerified: Boolean = false,
    val groupName: String = "",
    val groupMembers: Set<String> = emptySet(),
    val busy: Boolean = false,
    val message: String? = null,
    val isError: Boolean = false,
)

data class PeopleSnapshot(
    val accountId: String?,
    val deviceKey: String,
    val fingerprint: String,
    val contacts: List<ContactInfo>,
    val groups: List<RecipientGroupInfo>,
)

/** Encapsulates contact, device and recipient-group access for the People screen. */
class PeopleRepository(private val sharely: Sharely) {
    suspend fun load(): PeopleSnapshot = io {
        val device = sharely.client.deviceInfo()
        val contacts = sharely.client.listContacts()
        PeopleSnapshot(
            accountId = sharely.client.ownAccount()?.userId?.toHex(),
            deviceKey = device.publicKey.toHex(),
            fingerprint = device.fingerprint,
            contacts = contacts,
            groups = sharely.client.listRecipientGroups(),
        )
    }

    suspend fun addFromQr(name: String, scanned: String): ContactInfo = io {
        sharely.client.addContactFromQr(name, scanned)
    }

    suspend fun add(name: String, code: String, verified: Boolean): ContactInfo = io {
        val bytes = code.hexToBytes() ?: error("That is not an account ID or device key.")
        when (bytes.size) {
            32 -> sharely.client.addAccountContact(name, bytes, verified)
            64 -> sharely.client.addContact(name, bytes, verified)
            else -> error("An account ID has 64 characters and a device key 128.")
        }
    }

    suspend fun verifyByQr(contact: ContactInfo, scanned: String) {
        io { sharely.client.verifyContactByQr(contact.contactId, scanned) }
    }

    suspend fun verify(contact: ContactInfo) {
        io { sharely.client.verifyContact(contact.contactId) }
    }

    suspend fun refresh(contact: ContactInfo): ContactInfo = io {
        sharely.client.refreshContact(contact.contactId)
    }

    suspend fun rename(contact: ContactInfo, name: String) {
        io { sharely.client.renameContact(contact.contactId, name) }
    }

    suspend fun remove(contact: ContactInfo) {
        io { sharely.client.removeContact(contact.contactId) }
    }

    suspend fun deleteGroup(group: RecipientGroupInfo) {
        io { sharely.client.deleteRecipientGroup(group.groupId) }
    }

    suspend fun createGroup(name: String, memberContactIds: Set<String>, contacts: List<ContactInfo>): RecipientGroupInfo = io {
        val devices = contacts
            .filter { it.contactId.toHex() in memberContactIds }
            .flatMap { contact -> contact.devices.filterNot { it.revoked }.map { it.deviceId } }
        sharely.client.createRecipientGroup(name, devices)
    }
}

class PeopleViewModel(private val repository: PeopleRepository) : ViewModel() {
    var state by mutableStateOf(PeopleUiState())
        private set

    suspend fun load() {
        try {
            val snapshot = repository.load()
            state = state.copy(
                accountId = snapshot.accountId,
                deviceKey = snapshot.deviceKey,
                fingerprint = snapshot.fingerprint,
                contacts = snapshot.contacts,
                groups = snapshot.groups,
            )
        } catch (error: Exception) {
            show(error.userMessage(), error = true)
        }
    }

    fun setNewName(value: String) { state = state.copy(newName = value) }
    fun setNewCode(value: String) { state = state.copy(newCode = value) }
    fun setNewVerified(value: Boolean) { state = state.copy(newVerified = value) }
    fun setGroupName(value: String) { state = state.copy(groupName = value) }
    fun setGroupMember(contactId: String, selected: Boolean) {
        state = state.copy(groupMembers = if (selected) state.groupMembers + contactId else state.groupMembers - contactId)
    }

    fun addFromQr(scanned: String) = perform("Adding…") {
        val contact = repository.addFromQr(state.newName.trim(), scanned)
        reload()
        state = state.copy(newName = "")
        "Added ${contact.name} (${contact.devices.size} device(s)), verified by QR."
    }

    fun add(name: String, code: String, verified: Boolean) = perform("Adding…") {
        val contact = repository.add(name.trim(), code, verified)
        reload()
        state = state.copy(newName = "", newCode = "", newVerified = false)
        "Added ${contact.name} (${contact.devices.size} device(s))."
    }

    fun verifyByQr(contact: ContactInfo, scanned: String) = perform("Checking…") {
        repository.verifyByQr(contact, scanned)
        reload()
        "${contact.name} is verified by QR."
    }

    fun verify(contact: ContactInfo) = perform("Saving…") {
        repository.verify(contact)
        reload()
        "${contact.name} is marked as verified."
    }

    fun refresh(contact: ContactInfo) = perform("Fetching their devices…") {
        val updated = repository.refresh(contact)
        reload()
        "${updated.name} has ${updated.devices.count { !it.revoked }} device(s)."
    }

    fun rename(contact: ContactInfo, name: String) = perform("Renaming…") {
        repository.rename(contact, name.trim())
        reload()
        null
    }

    fun remove(contact: ContactInfo) = perform("Removing…") {
        repository.remove(contact)
        reload()
        "Removed ${contact.name}."
    }

    fun deleteGroup(group: RecipientGroupInfo) = perform("Deleting…") {
        repository.deleteGroup(group)
        reload()
        "Deleted ${group.name}."
    }

    fun createGroup(name: String, memberContactIds: Set<String>) = perform("Creating…") {
        val group = repository.createGroup(name.trim(), memberContactIds, state.contacts)
        reload()
        state = state.copy(groupName = "", groupMembers = emptySet())
        "Created ${group.name}. Send to it from the Inbox tab."
    }

    private suspend fun reload() {
        val snapshot = repository.load()
        state = state.copy(
            accountId = snapshot.accountId,
            deviceKey = snapshot.deviceKey,
            fingerprint = snapshot.fingerprint,
            contacts = snapshot.contacts,
            groups = snapshot.groups,
        )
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
        fun factory(sharely: Sharely): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(PeopleViewModel::class.java))
                    return PeopleViewModel(PeopleRepository(sharely)) as T
                }
            }
    }
}
