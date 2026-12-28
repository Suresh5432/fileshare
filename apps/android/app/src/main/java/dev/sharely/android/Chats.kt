package dev.sharely.android

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import androidx.core.app.NotificationCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.ChatList
import uniffi.sharely_ffi.Notice
import uniffi.sharely_ffi.SharelyClient
import uniffi.sharely_ffi.SharelyException
import uniffi.sharely_ffi.ShareSummary

/**
 * Follows the chats while the app is on the screen: what is new, notices of it, and files
 * that save themselves. In the background [ChatWorker] looks now and then.
 */
object Chats {
    private const val CHANNEL_ID = "messages"
    private const val NOTIFICATION_ID = 43
    private const val HERE_MILLIS = 30_000L
    private const val RETRY_MILLIS = 10_000L

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var visible = false
    private var following = false

    private val current = MutableStateFlow<ChatList?>(null)
    /** Every chat, friend and group; null until known, or without an account. */
    val list: StateFlow<ChatList?> = current

    private val looks = MutableStateFlow(0)
    /** Counts looks at the server, since an edit leaves [list] as it was. */
    val changes: StateFlow<Int> = looks

    /** Something new to show in the app, until it is answered. */
    val notice = MutableStateFlow<Notice?>(null)

    /** The chat on the screen: what comes in it is no news. */
    @Volatile
    var open: String? = null

    /** Files on their way, so none is saved twice at once. */
    private val arriving = ConcurrentHashMap.newKeySet<String>()

    /** The client if there is an account to chat with. Blocks. */
    fun client(context: Context): SharelyClient? = runCatching {
        val sharely = Sharely.get(context)
        sharely.client.takeIf { sharely.serverUrl != null && it.ownAccount() != null }
    }.getOrNull()

    @Synchronized
    fun show(context: Context) {
        visible = true
        if (following) return
        following = true
        scope.launch { follow(context.applicationContext) }
    }

    @Synchronized
    fun hide() {
        visible = false
    }

    @Synchronized
    private fun goesOn(): Boolean {
        if (!visible) following = false
        return visible
    }

    private suspend fun follow(context: Context) {
        val here = scope.launch {
            while (isActive) {
                runCatching { client(context)?.sayHere(true) }
                delay(HERE_MILLIS)
            }
        }
        var after = 0L
        var mark = ""
        while (goesOn()) {
            val client = client(context)
            if (client == null) {
                current.value = null
                after = 0L
                mark = ""
                delay(1_000)
                continue
            }
            try {
                // The server answers within 20 seconds, news or not. Requests are not news
                // to it, so they are looked for each time.
                val news = client.chatNews(after, mark)
                look(context)
                after = news.newest
                mark = news.mark
            } catch (_: Exception) {
                delay(RETRY_MILLIS)
            }
        }
        here.cancel()
        runCatching { client(context)?.sayHere(false) }
    }

    /** Ask the server what is new, tell the user, and save files. Blocks. */
    fun look(context: Context) {
        val client = client(context) ?: return
        val looked = client.lookForNotices()
        current.value = looked.chats
        looks.update { it + 1 }
        looked.notices.forEach { tell(context, it) }
        for (share in client.chatFilesToSave()) {
            // The chat still offers what could not be saved.
            runCatching { receive(context, share) { directory -> client.receiveFromMailbox(share, directory, null) } }
        }
    }

    /** After the user did something. */
    suspend fun refresh(context: Context) = io { look(context.applicationContext) }

    /** Save a file of a chat, in the app and in the phone's downloads. Blocks. */
    fun receive(context: Context, share: ByteArray, get: (directory: String) -> ShareSummary) {
        val id = share.toHex()
        if (!arriving.add(id)) return
        try {
            val directory = File(context.filesDir, "received")
            check(directory.isDirectory || directory.mkdirs()) { "Could not create the received-files folder." }
            val summary = get(directory.absolutePath)
            context.addToDownloads(File(summary.path), summary.mediaType)
        } finally {
            arriving.remove(id)
        }
        looks.update { it + 1 }
    }

    private fun tell(context: Context, news: Notice) {
        if (IncomingFiles.appVisible) {
            if (news.chat == null || news.chat != open) {
                notice.value = news
                if (news.chat != null) ChatLook.chime(context)
            }
            return
        }
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, context.getString(R.string.messages_channel_name), NotificationManager.IMPORTANCE_HIGH),
        )
        val tag = news.chat ?: "people-${news.text}"
        val intent = Intent(context, MainActivity::class.java)
        if (news.chat != null) intent.putExtra(MainActivity.EXTRA_OPEN_CHAT, news.chat)
        else intent.putExtra(MainActivity.EXTRA_OPEN_PEOPLE, true)
        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(news.title)
            .setContentText(news.text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(news.text))
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            // Who writes, and what, stays off the lock screen when the user hides such things.
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setContentIntent(
                PendingIntent.getActivity(
                    context,
                    tag.hashCode(),
                    intent,
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                ),
            )
            .setAutoCancel(true)
            .build()
        // Shows nothing if the user has not allowed notifications.
        manager.notify(tag, NOTIFICATION_ID, notification)
    }

    /** The user reads this chat now. */
    fun read(context: Context, key: String) {
        if (notice.value?.chat == key) notice.value = null
        context.getSystemService(NotificationManager::class.java).cancel(key, NOTIFICATION_ID)
    }
}

/** Put a received file in Downloads/Sharely. Before Android 10 it stays in the app. */
fun Context.addToDownloads(file: File, mediaType: String) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
    val values = ContentValues().apply {
        put(MediaStore.MediaColumns.DISPLAY_NAME, file.name)
        put(MediaStore.MediaColumns.MIME_TYPE, mediaType.ifEmpty { "application/octet-stream" })
        put(MediaStore.MediaColumns.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/Sharely")
        put(MediaStore.MediaColumns.IS_PENDING, 1)
    }
    val uri = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
        ?: error("The file could not be put in Downloads.")
    try {
        copyToUri(file, uri)
        contentResolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
    } catch (error: Exception) {
        contentResolver.delete(uri, null, null)
        throw error
    }
}

/** Looks for messages, requests and files while the app is not open, as often as Android lets it. */
class ChatWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result = try {
        if (!IncomingFiles.appVisible) io { Chats.look(applicationContext) }
        Result.success()
    } catch (_: SharelyException.Network) {
        Result.retry()
    } catch (_: Exception) {
        Result.success()
    }

    companion object {
        fun enable(context: Context) {
            val request = PeriodicWorkRequestBuilder<ChatWorker>(15, TimeUnit.MINUTES)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .build()
            WorkManager.getInstance(context.applicationContext)
                .enqueueUniquePeriodicWork("sharely-chats", ExistingPeriodicWorkPolicy.KEEP, request)
        }
    }
}
