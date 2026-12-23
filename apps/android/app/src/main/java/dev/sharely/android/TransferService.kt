package dev.sharely.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.IBinder
import android.net.wifi.WifiManager
import androidx.core.app.NotificationCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.SharelyException
import uniffi.sharely_ffi.ShareSummary
import uniffi.sharely_ffi.TransferListener
import uniffi.sharely_ffi.TransferProgress
import uniffi.sharely_ffi.TransferWatch
import java.io.File
import java.security.SecureRandom
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

/**
 * Owns receives, and sends over the internet, so they continue when the activity is
 * backgrounded. The notification shows a receive's progress and can cancel either.
 */
class TransferService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** The transfers running now, so Cancel reaches them. */
    private val watches = ConcurrentHashMap.newKeySet<TransferWatch>()
    private val running = AtomicInteger(0)

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_CANCEL) {
            watches.forEach { it.cancel() }
            if (running.get() == 0) stopSelf()
            return START_NOT_STICKY
        }
        val operation = intent?.getStringExtra(EXTRA_OPERATION)
            ?: return START_NOT_STICKY.also { if (running.get() == 0) stopSelf() }
        startForeground(NOTIFICATION_ID, notification("Preparing transfer…"))
        running.incrementAndGet()
        active.incrementAndGet()
        val watch = TransferWatch(ProgressNotifier(if (operation == OP_MAILBOX) "Downloading" else "Receiving"))
        watches.add(watch)
        scope.launch {
            try {
                val directory = File(filesDir, "received").apply {
                    check(isDirectory || mkdirs()) { "Could not create the received-files folder." }
                }
                val summary = when (operation) {
                    OP_NEARBY -> {
                        val knownOnly = intent?.getBooleanExtra(EXTRA_KNOWN_ONLY, true) ?: true
                        val deviceId = ByteArray(16).also(SecureRandom()::nextBytes)
                        update("Waiting for a sender on the local network…")
                        withMulticastLock {
                            if (knownOnly) sharelyReceiveKnown(directory, deviceId, watch)
                            else sharelyReceiveAny(directory, deviceId, watch)
                        }
                    }
                    OP_MAILBOX -> {
                        val shareId = intent?.getByteArrayExtra(EXTRA_SHARE_ID)
                            ?: error("The mailbox share id is missing.")
                        update("Downloading and decrypting from inbox…")
                        Sharely.get(this@TransferService).client.receiveFromMailbox(shareId, directory.absolutePath, watch)
                    }
                    OP_INTERNET -> {
                        update("Connecting to the sender…")
                        Sharely.get(this@TransferService).client
                            .receiveFileOverInternet(directory.absolutePath, INTERNET_ACCEPT_SECONDS, watch)
                    }
                    OP_INTERNET_SEND -> {
                        val source = intent?.getStringExtra(EXTRA_SOURCE) ?: error("The file to send is missing.")
                        val deviceId = intent?.getByteArrayExtra(EXTRA_DEVICE_ID) ?: error("The device to send to is missing.")
                        update("Waiting for the other device to accept…")
                        try {
                            Sharely.get(this@TransferService).client
                                .sendFileOverInternet(source, CHUNK_SIZE, deviceId, INTERNET_WAIT_SECONDS.toUInt(), watch)
                        } finally {
                            File(source).parentFile?.deleteRecursively()
                        }
                    }
                    else -> error("Unknown transfer operation.")
                }
                // The core saved it under the sender's file name, made safe.
                val file = if (operation == OP_INTERNET_SEND) null else File(summary.path)
                result(operation, summary, file, null)
            } catch (error: SharelyException.Cancelled) {
                result(operation, null, null, error.userMessage(), cancelled = true)
            } catch (error: Exception) {
                result(operation, null, null, error.userMessage())
            } finally {
                active.decrementAndGet()
                watches.remove(watch)
                watch.close()
                if (running.decrementAndGet() == 0) {
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    stopSelf()
                }
            }
        }
        return START_NOT_STICKY
    }

    private fun sharelyReceiveKnown(directory: File, deviceId: ByteArray, watch: TransferWatch): ShareSummary =
        Sharely.get(this).client.receiveFileFromKnownDevices(directory.absolutePath, deviceId, watch)

    private fun sharelyReceiveAny(directory: File, deviceId: ByteArray, watch: TransferWatch): ShareSummary =
        Sharely.get(this).client.receiveFile(directory.absolutePath, deviceId, watch)

    /**
     * Shows a receive's progress in the notification and tells the open screens,
     * at most a few times a second.
     */
    private inner class ProgressNotifier(private val verb: String) : TransferListener {
        @Volatile private var lastShown = 0L

        override fun progress(progress: TransferProgress) {
            val now = System.currentTimeMillis()
            val finished = progress.chunksDone == progress.chunkCount
            if (!finished && progress.chunksDone != 0u && now - lastShown < 250) return
            lastShown = now
            val percent = (progress.fraction * 100).toInt().coerceIn(0, 100)
            val text = "$verb: ${formatBytes(progress.bytesDone)} of ${formatBytes(progress.totalBytes)}"
            update(text, percent)
            sendBroadcast(Intent(ACTION_PROGRESS).setPackage(packageName).apply {
                putExtra(EXTRA_PERCENT, percent)
                putExtra(EXTRA_TEXT, text)
            })
        }
    }

    private fun update(text: String, percent: Int? = null) {
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification(text, percent))
    }

    /** [percent] null shows an indeterminate bar, for example while waiting for a sender. */
    private fun notification(text: String, percent: Int? = null): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL_ID, getString(R.string.transfer_channel_name), NotificationManager.IMPORTANCE_LOW),
            )
        }
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle(getString(R.string.transfer_notification_title))
            .setContentText(text)
            .setProgress(100, percent ?: 0, percent == null)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .addAction(0, getString(R.string.transfer_cancel), cancelIntent(this))
            .build()
    }

    private fun result(operation: String, summary: ShareSummary?, file: File?, error: String?, cancelled: Boolean = false) {
        sendBroadcast(Intent(ACTION_RESULT).setPackage(packageName).apply {
            putExtra(EXTRA_OPERATION, operation)
            putExtra(EXTRA_FILE, file?.absolutePath)
            putExtra(EXTRA_ERROR, error)
            putExtra(EXTRA_CANCELLED, cancelled)
            summary?.let {
                putExtra(EXTRA_SHARE_ID, it.shareId)
                putExtra(EXTRA_CHUNKS, it.chunkCount.toInt())
                putExtra(EXTRA_FILE_NAME, it.fileName)
                putExtra(EXTRA_MEDIA_TYPE, it.mediaType)
                putExtra(EXTRA_FINGERPRINT, it.peerFingerprint)
                putExtra(EXTRA_DEVICE_ID, it.peerDeviceId)
                putExtra(EXTRA_CONTACT, it.peerContactName)
            }
        })
    }

    override fun onDestroy() {
        // A receive still blocked in the client stops at its next chunk.
        watches.forEach { it.cancel() }
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        const val ACTION_RESULT = "dev.sharely.android.TRANSFER_RESULT"
        const val ACTION_PROGRESS = "dev.sharely.android.TRANSFER_PROGRESS"
        private const val ACTION_CANCEL = "dev.sharely.android.TRANSFER_CANCEL"
        const val EXTRA_PERCENT = "percent"
        const val EXTRA_TEXT = "text"
        const val EXTRA_CANCELLED = "cancelled"
        const val EXTRA_OPERATION = "operation"
        const val EXTRA_KNOWN_ONLY = "known_only"
        const val EXTRA_SHARE_ID = "share_id"
        const val EXTRA_FILE = "file"
        const val EXTRA_ERROR = "error"
        const val EXTRA_CHUNKS = "chunks"
        const val EXTRA_FILE_NAME = "file_name"
        const val EXTRA_MEDIA_TYPE = "media_type"
        const val EXTRA_FINGERPRINT = "fingerprint"
        const val EXTRA_DEVICE_ID = "device_id"
        const val EXTRA_CONTACT = "contact"
        const val OP_NEARBY = "nearby"
        const val OP_MAILBOX = "mailbox"
        const val OP_INTERNET = "internet"
        const val OP_INTERNET_SEND = "internet_send"
        const val EXTRA_SOURCE = "source"

        /** The sender is already waiting when this device accepts. */
        private const val INTERNET_ACCEPT_SECONDS = 120u

        private val active = AtomicInteger(0)

        /** Whether a transfer is running: a screen that was away may have missed its result. */
        val isRunning: Boolean get() = active.get() > 0

        private const val CHANNEL_ID = "transfers"
        private const val NOTIFICATION_ID = 41

        /** Cancel the running transfers. Chunks already received are kept. */
        fun cancel(context: Context) {
            context.startService(Intent(context, TransferService::class.java).setAction(ACTION_CANCEL))
        }

        private fun cancelIntent(context: Context): PendingIntent = PendingIntent.getService(
            context,
            0,
            Intent(context, TransferService::class.java).setAction(ACTION_CANCEL),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

        fun start(context: Context, operation: String, knownOnly: Boolean = true, shareId: ByteArray? = null) {
            val intent = Intent(context, TransferService::class.java)
                .putExtra(EXTRA_OPERATION, operation)
                .putExtra(EXTRA_KNOWN_ONLY, knownOnly)
            shareId?.let { intent.putExtra(EXTRA_SHARE_ID, it) }
            launch(context, intent)
        }

        /** Send [source] to a device over the internet; its directory is deleted afterwards. */
        fun sendOverInternet(context: Context, source: File, deviceId: ByteArray) {
            launch(
                context,
                Intent(context, TransferService::class.java)
                    .putExtra(EXTRA_OPERATION, OP_INTERNET_SEND)
                    .putExtra(EXTRA_SOURCE, source.absolutePath)
                    .putExtra(EXTRA_DEVICE_ID, deviceId),
            )
        }

        private fun launch(context: Context, intent: Intent) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) context.startForegroundService(intent)
            else context.startService(intent)
        }
    }
}
