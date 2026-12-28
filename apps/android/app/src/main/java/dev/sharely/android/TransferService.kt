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
import android.os.SystemClock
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
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import java.security.SecureRandom
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

/** How far a file is that this phone receives. The sender tells its name at the end. */
data class Incoming(val done: Long, val total: Long, val bytesPerSecond: Long) {
    val fraction: Float get() = if (total <= 0) 0f else (done.toFloat() / total).coerceIn(0f, 1f)
}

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
            Asking.answer(false)
            Outgoing.stopAll()
            if (running.get() == 0) stopSelf()
            return START_NOT_STICKY
        }
        val operation = intent?.getStringExtra(EXTRA_OPERATION)
            ?: return START_NOT_STICKY.also { if (running.get() == 0) stopSelf() }
        startForeground(NOTIFICATION_ID, notification("Preparing transfer…"))
        running.incrementAndGet()
        active.incrementAndGet()
        if (operation == OP_SEND) {
            scope.launch {
                try {
                    Outgoing.run(this@TransferService, ::update)
                } finally {
                    finished()
                }
            }
            return START_NOT_STICKY
        }
        val watch = TransferWatch(ProgressNotifier(if (operation == OP_MAILBOX) "Downloading" else "Receiving", operation == OP_NEARBY))
        watches.add(watch)
        scope.launch {
            if (operation == OP_NEARBY) {
                leaving = false
                nearby = watch
            }
            try {
                val directory = File(filesDir, "received").apply {
                    check(isDirectory || mkdirs()) { "Could not create the received-files folder." }
                }
                val summary = when (operation) {
                    OP_NEARBY -> {
                        val knownOnly = intent?.getBooleanExtra(EXTRA_KNOWN_ONLY, true) ?: true
                        val deviceId = ByteArray(16).also(SecureRandom()::nextBytes)
                        nearbyId = deviceId
                        waiting.value = true
                        // File after file, until the user has enough: a sender may bring several.
                        withMulticastLock { receiveNearby(directory, deviceId, knownOnly, watch) }
                        null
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
                    else -> error("Unknown transfer operation.")
                }
                if (summary != null) deliver(operation, summary)
            } catch (error: SharelyException.Cancelled) {
                result(operation, null, null, error.userMessage(), cancelled = true)
            } catch (error: Exception) {
                result(operation, null, null, error.userMessage())
            } finally {
                watches.remove(watch)
                if (nearby === watch) {
                    nearby = null
                    waiting.value = false
                }
                watch.close()
                finished()
            }
        }
        return START_NOT_STICKY
    }

    private fun finished() {
        active.decrementAndGet()
        if (running.decrementAndGet() == 0) {
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
    }

    /** The core saved it under the sender's file name, made safe; the user finds it in Downloads. */
    private fun deliver(operation: String, summary: ShareSummary) {
        val file = File(summary.path)
        val saved = runCatching { addToDownloads(file, summary.mediaType) }.isSuccess
        result(operation, summary, file, null, saved = saved)
        val name = summary.fileName.ifEmpty { file.name }
        val from = summary.peerContactName?.let { "From $it" } ?: "Received"
        if (Bell.fileCame(this, name, if (saved) "$from, saved in Downloads" else from) && !IncomingFiles.appVisible) {
            IncomingFiles.tellSaved(this, summary.shareId.toHex(), name, from)
        }
    }

    /** Until the user leaves or stops it, or it fails time and again. */
    private fun receiveNearby(directory: File, deviceId: ByteArray, knownOnly: Boolean, watch: TransferWatch) {
        var failures = 0
        while (!leaving) {
            arriving = false
            held.value = false
            update("Ready to receive from nearby devices")
            val began = SystemClock.elapsedRealtime()
            try {
                val one = if (knownOnly) sharelyReceiveKnown(directory, deviceId, watch)
                else sharelyReceiveAsking(directory, deviceId, watch)
                // Nothing when the user declined it.
                one?.let { deliver(OP_NEARBY, it) }
                failures = 0
            } catch (error: SharelyException.Cancelled) {
                throw error
            } catch (error: Exception) {
                // One sender who is refused or drops out does not end it for the next.
                failures = if (SystemClock.elapsedRealtime() - began < 1_000) failures + 1 else 0
                if (failures == 3) throw error
                result(OP_NEARBY, null, null, if (knownOnly && "not trusted" in error.userMessage()) REFUSED else error.userMessage())
            }
        }
    }

    private fun sharelyReceiveKnown(directory: File, deviceId: ByteArray, watch: TransferWatch): ShareSummary =
        Sharely.get(this).client.receiveFileFromKnownDevices(directory.absolutePath, deviceId, watch)

    private fun sharelyReceiveAsking(directory: File, deviceId: ByteArray, watch: TransferWatch): ShareSummary? {
        Asking.context = applicationContext
        return Sharely.get(this).client.receiveFileAsking(directory.absolutePath, deviceId, Asking, watch)
    }

    /**
     * Shows a receive's progress in the notification and on the open screens,
     * at most a few times a second.
     */
    private inner class ProgressNotifier(private val verb: String, private val nearby: Boolean) : TransferListener {
        private var lastShown = 0L
        private var began = 0L
        private var from = 0L

        override fun progress(progress: TransferProgress) {
            if (nearby) arriving = true
            val now = SystemClock.elapsedRealtime()
            val done = progress.bytesDone.toLong()
            // One notifier hears of file after file. What was here already took no time.
            if (began == 0L || done < from || incoming.value == null) {
                began = now
                from = done
            }
            val finished = progress.chunksDone == progress.chunkCount
            if (!finished && progress.chunksDone != 0u && now - lastShown < 250) return
            lastShown = now
            val total = progress.totalBytes.toLong()
            val took = now - began
            incoming.value = Incoming(done, total, if (took < 100) 0 else (done - from) * 1000 / took)
            update(
                "$verb: ${formatBytes(progress.bytesDone)} of ${formatBytes(progress.totalBytes)}",
                (progress.fraction * 100).toInt().coerceIn(0, 100),
            )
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

    private fun result(operation: String, summary: ShareSummary?, file: File?, error: String?, cancelled: Boolean = false, saved: Boolean = true) {
        incoming.value = null
        sendBroadcast(Intent(ACTION_RESULT).setPackage(packageName).apply {
            putExtra(EXTRA_OPERATION, operation)
            putExtra(EXTRA_FILE, file?.absolutePath)
            putExtra(EXTRA_ERROR, error)
            putExtra(EXTRA_CANCELLED, cancelled)
            putExtra(EXTRA_SAVED, saved)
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

    /** Android 15 ends transfers in the background after some hours. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        watches.forEach { it.cancel() }
        Outgoing.stopAll()
        stopSelf()
    }

    override fun onDestroy() {
        // A receive still blocked in the client stops at its next chunk.
        watches.forEach { it.cancel() }
        Asking.answer(false)
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        private const val REFUSED = "A device you do not know tried to send, and was refused. To let it, choose Everyone under \"Who can send to you\"."
        const val ACTION_RESULT = "dev.sharely.android.TRANSFER_RESULT"
        private const val ACTION_CANCEL = "dev.sharely.android.TRANSFER_CANCEL"
        const val EXTRA_SAVED = "saved"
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
        const val OP_SEND = "send"

        /** The sender is already waiting when this device accepts. */
        private const val INTERNET_ACCEPT_SECONDS = 120u

        private val active = AtomicInteger(0)

        /** Whether a transfer is running: a screen that was away may have missed its result. */
        val isRunning: Boolean get() = active.get() > 0

        private val incoming = MutableStateFlow<Incoming?>(null)

        /** The file that arrives now. */
        val arrivingFile: StateFlow<Incoming?> = incoming
        /** What this phone calls itself while it waits, or did last. */
        @Volatile
        var nearbyId: ByteArray? = null
            private set
        private val waiting = MutableStateFlow(false)

        /** Whether this phone is there for nearby devices to send to. */
        val isWaiting: StateFlow<Boolean> = waiting

        private const val CHANNEL_ID = "transfers"
        private const val NOTIFICATION_ID = 41

        @Volatile private var nearby: TransferWatch? = null

        /** A nearby sender's file is coming in. */
        @Volatile private var arriving = false

        /** Stop waiting once that file is here. */
        @Volatile private var leaving = false

        /** No longer wait for nearby devices. A file that is coming in still does. */
        fun stopWaiting() {
            leaving = true
            if (!arriving) {
                runCatching { nearby?.cancel() }
                Asking.answer(false)
            }
        }

        private val held = MutableStateFlow(false)

        /** Whether the file that arrives from nearby is held back. */
        val isPaused: StateFlow<Boolean> = held

        /** Hold a nearby sender's file, or let it go on. */
        fun pause(on: Boolean) {
            if (on && !arriving) return
            runCatching { nearby?.setPaused(on) }.onSuccess { held.value = on }
        }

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

        private fun launch(context: Context, intent: Intent) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) context.startForegroundService(intent)
            else context.startService(intent)
        }
    }
}
