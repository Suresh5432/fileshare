package dev.sharely.android

import android.content.Context
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import uniffi.sharely_ffi.AccountDeviceInfo
import uniffi.sharely_ffi.AccountInfo
import uniffi.sharely_ffi.AccountStatus
import uniffi.sharely_ffi.EntitlementInfo
import uniffi.sharely_ffi.JoinRequestInfo
import uniffi.sharely_ffi.UsageInfo

/** Account server operations used by the Account screen. */
class AccountRepository(private val sharely: Sharely) {
    fun serverUrl() = sharely.serverUrl.orEmpty()
    suspend fun deviceFingerprint() = io { sharely.client.deviceInfo().fingerprint }
    suspend fun account() = io { sharely.client.ownAccount() }
    suspend fun leftStatus() = io { sharely.client.leftAccountStatus() }
    suspend fun accountStatus() = io { sharely.client.accountStatus() }
    suspend fun dismissNotice() = io { sharely.client.dismissAccountNotice() }
    suspend fun createAccount() = io { sharely.client.createAccount() }
    suspend fun joinRequest(userId: ByteArray) = io { sharely.client.joinRequest(userId) }
    suspend fun joinAccount(userId: ByteArray) = io { sharely.client.joinAccount(userId) }
    suspend fun describeJoinRequest(request: String) = io { sharely.client.describeJoinRequest(request.trim()) }
    suspend fun approveDevice(request: String) = io { sharely.client.approveDevice(request.trim()) }
    suspend fun refreshAccount() = io { sharely.client.refreshAccount() }
    suspend fun reloadAccount() = account() to leftStatus()
    suspend fun usage(): UsageInfo = io { sharely.client.fetchUsage() }
    suspend fun entitlement(): EntitlementInfo = io { sharely.client.fetchEntitlement() }
    suspend fun deleteAccount() = io { sharely.client.deleteAccount() }
    suspend fun revoke(device: AccountDeviceInfo): AccountInfo = io {
        sharely.client.revokeDevice(device.deviceId).also { sharely.client.syncDocuments(0uL) }
    }
    fun connect(url: String) { sharely.connect(url) }
}

class AccountViewModel(repository: AccountRepository) : ViewModel() {
    val repository: AccountRepository = repository

    companion object {
        fun factory(context: Context, sharely: Sharely): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(AccountViewModel::class.java))
                    return AccountViewModel(AccountRepository(sharely)) as T
                }
            }
    }
}
