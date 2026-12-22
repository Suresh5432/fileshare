package dev.sharely.android

import android.app.Activity
import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import com.android.billingclient.api.ProductDetails
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.AccountDeviceInfo
import uniffi.sharely_ffi.AccountInfo
import uniffi.sharely_ffi.AccountStatus
import uniffi.sharely_ffi.EntitlementInfo
import uniffi.sharely_ffi.JoinRequestInfo
import uniffi.sharely_ffi.StoreProductsInfo
import uniffi.sharely_ffi.UsageInfo

/** Account server operations used by the Account screen. */
class AccountRepository(private val sharely: Sharely) {
    fun serverUrl() = sharely.serverUrl.orEmpty()
    suspend fun deviceFingerprint() = io { sharely.client.deviceInfo().fingerprint }
    suspend fun account() = io { sharely.client.ownAccount() }
    suspend fun leftStatus() = io { sharely.client.leftAccountStatus() }
    suspend fun accountStatus() = io { sharely.client.accountStatus() }
    suspend fun dismissNotice() = io { sharely.client.dismissAccountNotice() }
    suspend fun createAccount() = io { sharely.client.createAccount().also { runCatching { sharely.registerPush() } } }
    suspend fun joinRequest(userId: ByteArray) = io { sharely.client.joinRequest(userId) }
    suspend fun joinAccount(userId: ByteArray) = io {
        sharely.client.joinAccount(userId).also { runCatching { sharely.registerPush() } }
    }
    suspend fun describeJoinRequest(request: String) = io { sharely.client.describeJoinRequest(request.trim()) }
    suspend fun approveDevice(request: String) = io { sharely.client.approveDevice(request.trim()) }
    suspend fun refreshAccount() = io { sharely.client.refreshAccount() }
    suspend fun reloadAccount() = account() to leftStatus()
    suspend fun usage(): UsageInfo = io { sharely.client.fetchUsage() }
    suspend fun entitlement(): EntitlementInfo = io { sharely.client.fetchEntitlement() }
    suspend fun purchaseOptions() = io { sharely.client.purchaseOptions() }
    suspend fun submitPlayPurchase(token: String): EntitlementInfo =
        io { sharely.client.submitPurchase("play", token) }
    suspend fun deleteAccount() = io { sharely.client.deleteAccount() }
    suspend fun revoke(device: AccountDeviceInfo): AccountInfo = io {
        sharely.client.revokeDevice(device.deviceId).also { sharely.client.syncDocuments(0uL) }
    }
    fun connect(url: String) { sharely.connect(url) }
}

data class PlanUiState(
    val current: EntitlementInfo? = null,
    /**
     * What the server sells through Google Play; null until known, or when it
     * sells nothing (a free-only server), and then no purchase is offered.
     */
    val store: StoreProductsInfo? = null,
    val products: List<ProductDetails> = emptyList(),
)

class AccountViewModel(
    val repository: AccountRepository,
    private val billing: PlayBilling,
) : ViewModel() {
    var planState by mutableStateOf(PlanUiState())
        private set

    /** The last purchase problem, for the status line. */
    val purchaseProblem: StateFlow<String?> = billing.problem

    init {
        viewModelScope.launch {
            billing.confirmed.collect { plan ->
                if (plan != null) planState = planState.copy(current = plan)
            }
        }
    }

    /** Start over from the server: the account may not be the one shown before. */
    suspend fun loadPlan() {
        planState = PlanUiState()
        attempt { repository.entitlement() }?.let { planState = planState.copy(current = it) }
        attempt { repository.purchaseOptions() }?.let { planState = planState.copy(store = it.play) }
        // Anything bought while the app was closed reaches the server now.
        if (planState.store != null) attempt { billing.restore() }
    }

    suspend fun loadProducts(): String? {
        val store = planState.store ?: return null
        val products = billing.products(store.productIds)
        planState = planState.copy(products = products)
        return if (products.isEmpty()) "No plan is on sale in Google Play yet." else null
    }

    /** Open Play's purchase sheet; returns a problem to show, or null. */
    fun buy(activity: Activity, product: ProductDetails): String? {
        val store = planState.store ?: return "This plan cannot be bought right now."
        return billing.buy(activity, product, store.accountToken)
    }

    suspend fun restorePurchases(): String {
        billing.restore(all = true)
        val plan = repository.entitlement()
        planState = planState.copy(current = plan)
        return if (plan.planId == "free") "No subscription found for this Google account." else "Paid plan restored."
    }

    /** The plan is extra information: offline, the screen works without it. */
    private suspend fun <T> attempt(block: suspend () -> T): T? = try {
        block()
    } catch (error: CancellationException) {
        throw error
    } catch (_: Exception) {
        null
    }

    companion object {
        fun factory(context: Context, sharely: Sharely): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(AccountViewModel::class.java))
                    val repository = AccountRepository(sharely)
                    return AccountViewModel(repository, PlayBilling.get(context, repository)) as T
                }
            }
    }
}
