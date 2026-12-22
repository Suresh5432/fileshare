package dev.sharely.android

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.net.Uri
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalContext
import com.android.billingclient.api.BillingClient
import com.android.billingclient.api.BillingClient.BillingResponseCode
import com.android.billingclient.api.BillingClientStateListener
import com.android.billingclient.api.BillingFlowParams
import com.android.billingclient.api.BillingResult
import com.android.billingclient.api.PendingPurchasesParams
import com.android.billingclient.api.ProductDetails
import com.android.billingclient.api.Purchase
import com.android.billingclient.api.PurchasesUpdatedListener
import com.android.billingclient.api.QueryProductDetailsParams
import com.android.billingclient.api.QueryPurchasesParams
import com.android.billingclient.api.queryProductDetails
import com.android.billingclient.api.queryPurchasesAsync
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.sharely_ffi.EntitlementInfo
import java.text.DateFormat
import java.util.Date
import kotlin.coroutines.resume

/**
 * Google Play subscriptions. The app only runs the purchase sheet: every
 * purchase Play reports goes to the server, which checks it with Google,
 * acknowledges it and grants the plan. Purchases the server has not seen yet
 * (bought offline, or while the app was closed) are sent again by [restore].
 */
class PlayBilling(context: Context, private val account: AccountRepository) : PurchasesUpdatedListener {
    private val client = BillingClient.newBuilder(context.applicationContext)
        .setListener(this)
        .enablePendingPurchases(PendingPurchasesParams.newBuilder().enableOneTimeProducts().build())
        .build()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val connecting = Mutex()

    /** The plan after the server confirmed a purchase. */
    val confirmed = MutableStateFlow<EntitlementInfo?>(null)

    /** The last purchase problem, for the status line. */
    val problem = MutableStateFlow<String?>(null)

    private suspend fun connect(): Boolean = connecting.withLock {
        if (client.isReady) return@withLock true
        suspendCancellableCoroutine { continuation ->
            client.startConnection(object : BillingClientStateListener {
                override fun onBillingSetupFinished(result: BillingResult) {
                    if (continuation.isActive) continuation.resume(result.responseCode == BillingResponseCode.OK)
                }

                override fun onBillingServiceDisconnected() {
                    // The next call connects again.
                }
            })
        }
    }

    /** The subscriptions on sale, as Play describes them (name and local price). */
    suspend fun products(productIds: List<String>): List<ProductDetails> {
        if (!connect()) throw IllegalStateException("Google Play is not available on this device.")
        val params = QueryProductDetailsParams.newBuilder()
            .setProductList(
                productIds.map {
                    QueryProductDetailsParams.Product.newBuilder()
                        .setProductId(it)
                        .setProductType(BillingClient.ProductType.SUBS)
                        .build()
                },
            )
            .build()
        val result = client.queryProductDetails(params)
        if (result.billingResult.responseCode != BillingResponseCode.OK) {
            throw IllegalStateException("Google Play: ${result.billingResult.debugMessage}")
        }
        return result.productDetailsList.orEmpty()
    }

    /**
     * Open Play's purchase sheet. [accountToken] binds the purchase to this
     * account; the server refuses a purchase without it. Returns a problem to
     * show, or null once the sheet is open.
     */
    fun buy(activity: Activity, product: ProductDetails, accountToken: String): String? {
        val offer = product.subscriptionOfferDetails?.firstOrNull() ?: return "This plan cannot be bought right now."
        val params = BillingFlowParams.newBuilder()
            .setProductDetailsParamsList(
                listOf(
                    BillingFlowParams.ProductDetailsParams.newBuilder()
                        .setProductDetails(product)
                        .setOfferToken(offer.offerToken)
                        .build(),
                ),
            )
            .setObfuscatedAccountId(accountToken)
            .build()
        val result = client.launchBillingFlow(activity, params)
        return if (result.responseCode == BillingResponseCode.OK) null else "Google Play: ${result.debugMessage}"
    }

    override fun onPurchasesUpdated(result: BillingResult, purchases: MutableList<Purchase>?) {
        when (result.responseCode) {
            BillingResponseCode.OK -> purchases?.toList()?.let { scope.launch { submit(it) } }
            BillingResponseCode.USER_CANCELED -> Unit
            BillingResponseCode.ITEM_ALREADY_OWNED -> scope.launch { restore(all = true) }
            else -> problem.value = "Google Play: ${result.debugMessage}"
        }
    }

    /** Hand purchases to the server. A pending payment waits for Play's next update. */
    private suspend fun submit(purchases: List<Purchase>) {
        for (purchase in purchases) {
            if (purchase.purchaseState != Purchase.PurchaseState.PURCHASED) {
                problem.value = "The payment is pending. The plan starts when Google Play confirms it."
                continue
            }
            runCatching { account.submitPlayPurchase(purchase.purchaseToken) }
                .onSuccess {
                    confirmed.value = it
                    problem.value = null
                }
                .onFailure { problem.value = it.userMessage() }
        }
    }

    /**
     * Send the server the purchases it has not acknowledged yet, or with [all]
     * every current one (Restore purchases).
     */
    suspend fun restore(all: Boolean = false) {
        if (!connect()) return
        val params = QueryPurchasesParams.newBuilder().setProductType(BillingClient.ProductType.SUBS).build()
        val result = client.queryPurchasesAsync(params)
        if (result.billingResult.responseCode != BillingResponseCode.OK) return
        submit(result.purchasesList.filter { all || !it.isAcknowledged })
    }

    companion object {
        @Volatile
        private var instance: PlayBilling? = null

        fun get(context: Context, account: AccountRepository): PlayBilling =
            instance ?: synchronized(this) {
                instance ?: PlayBilling(context, account).also { instance = it }
            }
    }
}

private fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

/** The account's plan, and buying or managing the paid one through Google Play. */
@Composable
fun PlanSection(viewModel: AccountViewModel, state: ActionState) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val problem by viewModel.purchaseProblem.collectAsState()
    val plan = viewModel.planState

    LaunchedEffect(viewModel) { viewModel.loadPlan() }
    LaunchedEffect(problem) { problem?.let { state.show(it, error = true) } }

    SectionTitle("Plan")
    val current = plan.current
    if (current != null) {
        val paid = current.planId != "free"
        Text(if (paid) "Paid plan" else "Free plan", style = MaterialTheme.typography.titleSmall)
        current.validUntil?.takeIf { paid }?.let { until ->
            val date = DateFormat.getDateInstance().format(Date(until.toLong() * 1000))
            Text("Paid up to $date", style = MaterialTheme.typography.bodySmall)
        }
        if (paid) {
            TextButton(onClick = {
                val uri = Uri.parse("https://play.google.com/store/account/subscriptions?package=${context.packageName}")
                context.startActivity(Intent(Intent.ACTION_VIEW, uri))
            }) { Text("Manage subscription in Google Play") }
        }
    }
    if (plan.store == null) return
    if (plan.products.isEmpty()) {
        WideButton("See the paid plan", enabled = !state.busy) {
            scope.perform(state, "Loading plans…") { viewModel.loadProducts() }
        }
    }
    plan.products.forEach { product ->
        val price = product.subscriptionOfferDetails?.firstOrNull()
            ?.pricingPhases?.pricingPhaseList?.lastOrNull()?.formattedPrice
        WideButton(
            if (price != null) "Subscribe: ${product.name}, $price" else "Subscribe: ${product.name}",
            enabled = !state.busy && current?.planId == "free",
        ) {
            val activity = context.findActivity()
            if (activity == null) {
                state.show("Open Sharely again and retry.", error = true)
            } else {
                viewModel.buy(activity, product)?.let { state.show(it, error = true) }
            }
        }
    }
    TextButton(enabled = !state.busy, onClick = {
        scope.perform(state, "Restoring purchases…") { viewModel.restorePurchases() }
    }) { Text("Restore purchases") }
}
