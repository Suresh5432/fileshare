package dev.sharely.android

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.Data
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.google.android.gms.tasks.Tasks
import com.google.firebase.FirebaseApp
import com.google.firebase.FirebaseOptions
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import java.util.concurrent.TimeUnit

/**
 * Wake-ups through Firebase Cloud Messaging. A push says only what kind of thing is
 * waiting and its id; the app then fetches it from Sharely's server with its own
 * sign-in. Google never sees a name, a sender or any content.
 */
object Push {
    /** Whether this build has Firebase settings (`SHARELY_FCM_*` in build.gradle.kts). */
    val configured: Boolean get() = BuildConfig.FCM_PROJECT_ID.isNotEmpty()

    fun initialize(context: Context) {
        if (!configured || FirebaseApp.getApps(context).isNotEmpty()) return
        FirebaseApp.initializeApp(
            context,
            FirebaseOptions.Builder()
                .setProjectId(BuildConfig.FCM_PROJECT_ID)
                .setApplicationId(BuildConfig.FCM_APP_ID)
                .setApiKey(BuildConfig.FCM_API_KEY)
                .setGcmSenderId(BuildConfig.FCM_SENDER_ID)
                .build(),
        )
    }

    /** This install's push token. Blocks; call it off the main thread. */
    fun token(): String = Tasks.await(FirebaseMessaging.getInstance().token, 30, TimeUnit.SECONDS)

    /** Make the token useless, so nothing can wake this install any more. Blocks. */
    fun deleteToken() {
        Tasks.await(FirebaseMessaging.getInstance().deleteToken(), 30, TimeUnit.SECONDS)
    }

    /** Fetch what a push announced. Blocks, and throws if the server is not reached. */
    fun handle(context: Context, kind: String?, shareId: String?) {
        when (kind) {
            "mailbox_share" -> shareId?.let { IncomingFiles.checkMailbox(context, it) }
            "signal" -> IncomingFiles.checkRequests(context)
            // Messages, friend requests and invitations. The open app hears of them by itself.
            "chat" -> if (!IncomingFiles.appVisible) Chats.look(context)
            "sync_doc" -> if (Sharely.get(context).backgroundDocumentSyncEnabled) DocumentSyncWorker.runOnce(context)
            // "clipboard": Android lets only the app on screen use the clipboard.
        }
    }
}

class PushService : FirebaseMessagingService() {
    override fun onNewToken(token: String) {
        // If this fails, the next launch registers it.
        runCatching { Sharely.get(this).registerPush(token) }
    }

    // Runs on a thread of its own, with about 20 seconds to finish.
    override fun onMessageReceived(message: RemoteMessage) {
        val kind = message.data["kind"]
        val shareId = message.data["share_id"]
        try {
            Push.handle(this, kind, shareId)
        } catch (_: Exception) {
            PushRetryWorker.enqueue(this, kind, shareId)
        }
    }
}

/** Tries again when the server could not be reached as the push arrived. */
class PushRetryWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result = try {
        io { Push.handle(applicationContext, inputData.getString(KEY_KIND), inputData.getString(KEY_SHARE_ID)) }
        Result.success()
    } catch (_: Exception) {
        if (runAttemptCount < 5) Result.retry() else Result.failure()
    }

    companion object {
        private const val KEY_KIND = "kind"
        private const val KEY_SHARE_ID = "share_id"

        fun enqueue(context: Context, kind: String?, shareId: String?) {
            WorkManager.getInstance(context.applicationContext).enqueueUniqueWork(
                "sharely-push-$kind-$shareId",
                ExistingWorkPolicy.REPLACE,
                OneTimeWorkRequestBuilder<PushRetryWorker>()
                    .setInputData(Data.Builder().putString(KEY_KIND, kind).putString(KEY_SHARE_ID, shareId).build())
                    .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                    .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                    .build(),
            )
        }
    }
}
