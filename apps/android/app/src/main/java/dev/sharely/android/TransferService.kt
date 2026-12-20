package dev.sharely.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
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
import uniffi.sharely_ffi.ShareSummary
import java.io.File
import java.security.SecureRandom

/** Owns receive operations so they continue when the activity is backgrounded. */
class TransferService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val operation = intent?.getStringExtra(EXTRA_OPERATION)
            ?: return START_NOT_STICKY.also { stopSelf(startId) }
        startForeground(NOTIFICATION_ID, notification("Preparing transfer…"))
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
                            if (knownOnly) sharelyReceiveKnown(directory, deviceId)
                            else sharelyReceiveAny(directory, deviceId)
                        }
                    }
                    OP_MAILBOX -> {
                        val shareId = intent?.getByteArrayExtra(EXTRA_SHARE_ID)
                            ?: error("The mailbox share id is missing.")
                        update("Downloading and decrypting from inbox…")
                        Sharely.get(this@TransferService).client.receiveFromMailbox(shareId, directory.absolutePath)
                    }
                    else -> error("Unknown transfer operation.")
                }
                // The core saved it under the sender's file name, made safe.
                result(summary, File(summary.path), null)
                update("Transfer complete")
            } catch (error: Exception) {
                result(null, null, error.userMessage())
                update("Transfer failed")
            } finally {
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf(startId)
            }
        }
        return START_NOT_STICKY
    }

    private fun sharelyReceiveKnown(directory: File, deviceId: ByteArray): ShareSummary =
        Sharely.get(this).client.receiveFileFromKnownDevices(directory.absolutePath, deviceId)

    private fun sharelyReceiveAny(directory: File, deviceId: ByteArray): ShareSummary =
        Sharely.get(this).client.receiveFile(directory.absolutePath, deviceId)

    private fun update(text: String) {
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification(text))
    }

    private fun notification(text: String): Notification {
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
            .setProgress(0, 0, true)
            .setOngoing(true)
            .build()
    }

    private fun result(summary: ShareSummary?, file: File?, error: String?) {
        sendBroadcast(Intent(ACTION_RESULT).setPackage(packageName).apply {
            putExtra(EXTRA_FILE, file?.absolutePath)
            putExtra(EXTRA_ERROR, error)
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
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        const val ACTION_RESULT = "dev.sharely.android.TRANSFER_RESULT"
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

        private const val CHANNEL_ID = "transfers"
        private const val NOTIFICATION_ID = 41

        fun start(context: Context, operation: String, knownOnly: Boolean = true, shareId: ByteArray? = null) {
            val intent = Intent(context, TransferService::class.java)
                .putExtra(EXTRA_OPERATION, operation)
                .putExtra(EXTRA_KNOWN_ONLY, knownOnly)
            shareId?.let { intent.putExtra(EXTRA_SHARE_ID, it) }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) context.startForegroundService(intent)
            else context.startService(intent)
        }
    }
}
