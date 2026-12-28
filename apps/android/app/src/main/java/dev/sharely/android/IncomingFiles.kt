package dev.sharely.android

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONArray
import org.json.JSONObject

/** How long a sender waits for the other device, and so how long a request counts. */
const val INTERNET_WAIT_SECONDS = 300

/** Another device wants to send a file directly, and waits for this one to accept. */
data class IncomingRequest(
    /** Device id, in hex. */
    val sender: String,
    val senderName: String,
    /** Unix seconds, by the sender's clock. */
    val sentAt: Long,
)

/**
 * Files on offer to this device: ones waiting in the mailbox, which it only announces,
 * and direct sends, which it keeps until they are answered or out of date. The server
 * hands out each request once, so they are saved in case the process ends.
 */
object IncomingFiles {
    private const val CHANNEL_ID = "incoming"
    private const val PREFERENCE = "incoming_requests"
    private const val OFFER = "offer"

    private val current = MutableStateFlow<List<IncomingRequest>>(emptyList())
    val requests: StateFlow<List<IncomingRequest>> = current

    /** Set while a screen is showing: it lists requests itself. */
    @Volatile
    var appVisible = false

    fun load(context: Context) {
        val saved = preferences(context).getString(PREFERENCE, null) ?: return
        val requests = runCatching {
            val list = JSONArray(saved)
            List(list.length()) { index ->
                val item = list.getJSONObject(index)
                IncomingRequest(item.getString("sender"), item.getString("name"), item.getLong("sent_at"))
            }
        }.getOrDefault(emptyList())
        update(context) { requests }
    }

    /** Ask the server whether another device wants to send. Blocks. */
    fun checkRequests(context: Context) {
        update(context) { it }
        val sharely = Sharely.get(context)
        if (sharely.serverUrl == null) return
        val client = sharely.client
        if (client.ownAccount() == null) return
        while (true) {
            val signals = client.receiveSignals()
            if (signals.isEmpty()) return
            for (signal in signals) {
                if (signal.kind != "sharely.receive") continue
                val contact = signal.contactId?.let { id -> client.listContacts().firstOrNull { it.contactId.contentEquals(id) } }
                val request = IncomingRequest(
                    sender = signal.senderDeviceId.toHex(),
                    senderName = contact?.name ?: "Your device ${signal.senderName}",
                    sentAt = signal.sentAt.toLong(),
                )
                if (!isCurrent(request)) continue
                update(context) { waiting -> waiting.filterNot { it.sender == request.sender } + request }
                if (!appVisible && wanted(client)) {
                    notify(
                        context,
                        tag = "request-${request.sender}",
                        title = "${request.senderName} wants to send you a file",
                        text = "Open Sharely to receive it. They wait about ${INTERNET_WAIT_SECONDS / 60} minutes.",
                        timeoutMillis = (request.sentAt + INTERNET_WAIT_SECONDS) * 1000 - System.currentTimeMillis(),
                    )
                }
            }
        }
    }

    /** Announce the file with this id if it is in the mailbox. Blocks. */
    fun checkMailbox(context: Context, shareId: String) {
        val sharely = Sharely.get(context)
        if (sharely.serverUrl == null) return
        // Files of a synced folder open from the folder. A stranger's cannot be received.
        val entry = sharely.client.mailboxInbox().firstOrNull { it.shareId.toHex() == shareId } ?: return
        val sender = entry.senderName ?: return
        if (entry.folderTitle != null || !wanted(sharely.client)) return
        notify(
            context,
            tag = "share-$shareId",
            title = "$sender sent you a file",
            text = "${entry.fileName?.let { "$it, " }.orEmpty()}${formatBytes(entry.sizeBytes)}. It waits in your inbox.",
        )
    }

    /** Whether the user wants to be told of files. */
    private fun wanted(client: uniffi.sharely_ffi.SharelyClient) = runCatching { client.noticeChoices().files }.getOrDefault(true)

    /** Someone nearby offers a file while no screen shows the question. */
    fun tellOffer(context: Context, file: uniffi.sharely_ffi.OfferedFile) {
        if (appVisible) return
        notify(context, OFFER, "${file.saidName.ifBlank { "A device nearby" }} wants to send you a file", "Open Sharely to accept or decline ${file.fileName.ifEmpty { "it" }}.")
    }

    fun forgetOffer(context: Context) = manager(context).cancel(OFFER, NOTIFICATION_ID)

    fun tellSaved(context: Context, share: String, name: String, from: String) =
        notify(context, "share-$share", name, "$from. It is saved in Downloads.")

    /** The user answered this request, either way. */
    fun remove(context: Context, request: IncomingRequest) {
        update(context) { waiting -> waiting.filterNot { it.sender == request.sender } }
        manager(context).cancel("request-${request.sender}", NOTIFICATION_ID)
    }

    private fun isCurrent(request: IncomingRequest) =
        request.sentAt + INTERNET_WAIT_SECONDS > System.currentTimeMillis() / 1000

    @Synchronized
    private fun update(context: Context, change: (List<IncomingRequest>) -> List<IncomingRequest>) {
        val next = change(current.value).filter(::isCurrent)
        if (next == current.value) return
        current.value = next
        val saved = JSONArray()
        next.forEach { saved.put(JSONObject().put("sender", it.sender).put("name", it.senderName).put("sent_at", it.sentAt)) }
        preferences(context).edit().putString(PREFERENCE, saved.toString()).apply()
    }

    private fun notify(context: Context, tag: String, title: String, text: String, timeoutMillis: Long? = null) {
        manager(context).createNotificationChannel(
            NotificationChannel(CHANNEL_ID, context.getString(R.string.incoming_channel_name), NotificationManager.IMPORTANCE_HIGH),
        )
        val open = PendingIntent.getActivity(
            context,
            1,
            Intent(context, MainActivity::class.java).putExtra(MainActivity.EXTRA_OPEN_INBOX, true),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            // Who sends files stays off the lock screen when the user hides such things.
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setContentIntent(open)
            .setAutoCancel(true)
            .apply { timeoutMillis?.let { setTimeoutAfter(it.coerceAtLeast(1)) } }
            .build()
        // Shows nothing if the user has not allowed notifications.
        manager(context).notify(tag, NOTIFICATION_ID, notification)
    }

    private const val NOTIFICATION_ID = 42

    private fun manager(context: Context) = context.getSystemService(NotificationManager::class.java)

    private fun preferences(context: Context) = context.getSharedPreferences("sharely", Context.MODE_PRIVATE)
}
