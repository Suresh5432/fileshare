package dev.sharely.android

import android.app.Activity
import android.content.ClipData
import android.content.BroadcastReceiver
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.provider.OpenableColumns
import androidx.activity.result.contract.ActivityResultContract
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.sharely_ffi.SharelyClient
import uniffi.sharely_ffi.SharelyException
import uniffi.sharely_ffi.BackgroundUploader
import java.io.File
import java.util.UUID

/** Chunk size for uploads; well under the server's 16 MiB chunk limit. */
const val CHUNK_SIZE: UInt = 1_048_576u

/**
 * The app's one client. Every call into it blocks, so call it through [io]. The
 * server address is kept in preferences and connected on first use.
 */
class Sharely private constructor(private val context: Context) {
    private val database = File(context.filesDir, "sharely.sqlite")

    // The device key seed is sealed by Android Keystore; an install from before
    // this is sealed on its first start.
    private val opened: Result<SharelyClient> by lazy {
        runCatching {
            SharelyClient.withKeystore(database.absolutePath, deviceName(), DeviceKeystore()).also { client ->
                serverUrl?.let { url -> runCatching { client.connectServer(url) } }
                client.setBackgroundUploader(AndroidBackgroundUploader(context))
            }
        }
    }

    /** The client. Check [openError] first: this throws if it could not open. */
    val client: SharelyClient get() = opened.getOrThrow()

    /** Why the client could not open, for example a keystore key that is gone. */
    val openError: String? get() = opened.exceptionOrNull()?.userMessage()

    private val preferences = context.getSharedPreferences("sharely", Context.MODE_PRIVATE)

    /** The name the user gave the phone, or its model; used only for new devices. */
    private fun deviceName(): String =
        Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)
            ?.takeIf { it.isNotBlank() }
            ?: Build.MODEL

    /** The saved server, or the one this build was made for (`SHARELY_DEFAULT_SERVER`). */
    var serverUrl: String?
        get() = preferences.getString("server_url", null)
            ?: BuildConfig.DEFAULT_SERVER.takeIf { it.isNotEmpty() }
        private set(value) = preferences.edit().putString("server_url", value).apply()

    /** Otherwise someone unknown can offer a file, and the user is asked. */
    var receiveKnownDevicesOnly: Boolean
        get() = preferences.getBoolean("receive_known_devices_only", false)
        set(value) = preferences.edit().putBoolean("receive_known_devices_only", value).apply()

    var backgroundDocumentSyncEnabled: Boolean
        get() = preferences.getBoolean("background_document_sync", false)
        set(value) = preferences.edit().putBoolean("background_document_sync", value).apply()

    /** Off until the user opts in from Settings; reports are sent on a later launch. */
    var crashReportingEnabled: Boolean
        get() = crashReportingEnabled(context)
        set(value) = setCrashReportingEnabled(context, value)

    /** On until the user turns it off; does nothing in a build without Firebase. */
    var pushEnabled: Boolean
        get() = preferences.getBoolean("push_enabled", true)
        private set(value) = preferences.edit().putBoolean("push_enabled", value).apply()

    /** Tell the server how to wake this device. Blocks. */
    fun registerPush(token: String? = null) {
        if (!Push.configured || !pushEnabled || serverUrl == null || client.ownAccount() == null) return
        client.registerPushToken("fcm", token ?: Push.token())
    }

    /** Blocks. Offline, turning it on takes effect at the next launch. */
    fun setPush(enabled: Boolean) {
        pushEnabled = enabled
        if (enabled) {
            runCatching { registerPush() }
        } else {
            runCatching { client.unregisterPushToken() }
            // The server drops a token Google no longer knows, had it not heard.
            runCatching { Push.deleteToken() }
        }
    }

    /** Send pending reports only with the user's opt-in, an account and a server. */
    fun flushCrashReports() {
        if (!crashReportingEnabled || serverUrl == null) return
        val client = opened.getOrNull() ?: return
        if (client.ownAccount() == null) return
        CrashReportRepository(context).submitPending(client)
    }

    fun directorySyncTree(docId: ByteArray): Uri? =
        preferences.getString("directory_sync_${docId.toHex()}", null)?.let(Uri::parse)

    fun setDirectorySyncTree(docId: ByteArray, tree: Uri?) {
        val key = "directory_sync_${docId.toHex()}"
        if (tree == null) preferences.edit().remove(key).apply()
        else preferences.edit().putString(key, tree.toString()).apply()
    }

    /** Check and save the server address. Plain http works only for localhost. */
    fun connect(url: String) {
        client.connectServer(url.trim())
        serverUrl = url.trim()
    }

    fun cancelBackgroundWork(shareId: ByteArray, chunkCount: UInt) {
        AndroidBackgroundUploader(context).cancel(shareId, chunkCount)
    }

    /**
     * Erase this device's Sharely data and keys so the app starts as a new device.
     * Only for when the keys cannot be unlocked: nothing here can be recovered.
     */
    fun eraseThisDevice() {
        context.filesDir.listFiles()?.forEach { it.deleteRecursively() }
        DeviceKeystore.forget()
        synchronized(Companion) { instance = null }
    }

    companion object {
        @Volatile
        private var instance: Sharely? = null

        fun get(context: Context): Sharely =
            instance ?: synchronized(this) {
                instance ?: Sharely(context.applicationContext).also { instance = it }
            }
    }
}

/** A received file: where it is, its type, and the name to offer it under. */
data class ReceivedFile(val file: File, val mediaType: String, val name: String = file.name)

/** The type a file name's extension suggests. */
fun mediaTypeOf(name: String): String =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
        ?: "application/octet-stream"

/** Show a file the app holds in another app, which may only read this one file. */
fun Context.viewFile(file: ReceivedFile) {
    val uri = FileProvider.getUriForFile(this, "$packageName.files", file.file, file.name)
    startActivity(
        Intent(Intent.ACTION_VIEW)
            .setDataAndType(uri, file.mediaType)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
    )
}

/** "Save as" offering the file's own name and type. */
class SaveReceivedFile : ActivityResultContract<ReceivedFile, Uri?>() {
    override fun createIntent(context: Context, input: ReceivedFile): Intent =
        Intent(Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType(input.mediaType.ifEmpty { "application/octet-stream" })
            .putExtra(Intent.EXTRA_TITLE, input.name)

    override fun parseResult(resultCode: Int, intent: Intent?): Uri? =
        if (resultCode == Activity.RESULT_OK) intent?.data else null
}

/** Run a blocking client call off the main thread. */
suspend fun <T> io(block: () -> T): T = withContext(Dispatchers.IO) { block() }

/** A message for the user from a failed call. */
fun Throwable.userMessage(): String = when (this) {
    is SharelyException.Network -> "Could not reach the server: $v1"
    is SharelyException.LimitReached -> v1
    is SharelyException.Operation -> v1
    is SharelyException.StaleAccountChain -> "This device's account list is out of date. Refresh the account and try again."
    is SharelyException.Cancelled -> "Cancelled. What already arrived is kept, so receiving the same share again continues from there."
    else -> message ?: javaClass.simpleName
}

fun ByteArray.toHex(): String = joinToString("") { byte -> "%02x".format(byte) }

@Suppress("DEPRECATION")
fun Context.registerTransferReceiver(receiver: BroadcastReceiver) {
    val filter = IntentFilter(TransferService.ACTION_RESULT)
    if (Build.VERSION.SDK_INT >= 33) registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
    else registerReceiver(receiver, filter)
}

fun Intent.toShareSummary(): uniffi.sharely_ffi.ShareSummary? {
    val shareId = getByteArrayExtra(TransferService.EXTRA_SHARE_ID) ?: return null
    val chunks = getIntExtra(TransferService.EXTRA_CHUNKS, -1)
    if (chunks < 0) return null
    return uniffi.sharely_ffi.ShareSummary(
        shareId = shareId,
        chunkCount = chunks.toUInt(),
        path = getStringExtra(TransferService.EXTRA_FILE).orEmpty(),
        fileName = getStringExtra(TransferService.EXTRA_FILE_NAME).orEmpty(),
        mediaType = getStringExtra(TransferService.EXTRA_MEDIA_TYPE) ?: "application/octet-stream",
        peerFingerprint = getStringExtra(TransferService.EXTRA_FINGERPRINT).orEmpty(),
        peerDeviceId = getByteArrayExtra(TransferService.EXTRA_DEVICE_ID) ?: ByteArray(0),
        peerContactName = getStringExtra(TransferService.EXTRA_CONTACT),
    )
}

fun String.hexToBytes(): ByteArray? {
    val text = trim().lowercase()
    if (text.length % 2 != 0 || text.any { it !in "0123456789abcdef" }) return null
    return ByteArray(text.length / 2) { i -> text.substring(i * 2, i * 2 + 2).toInt(16).toByte() }
}

fun formatBytes(bytes: ULong): String {
    val value = bytes.toDouble()
    return when {
        value >= 1_073_741_824 -> "%.1f GB".format(value / 1_073_741_824)
        value >= 1_048_576 -> "%.1f MB".format(value / 1_048_576)
        value >= 1024 -> "%.1f KB".format(value / 1024)
        else -> "$bytes bytes"
    }
}

/** The name a document provider gives a picked file, made safe for a file name. */
fun Context.displayName(uri: Uri): String {
    // A file the app holds itself, such as a received one passed on, has no provider to ask.
    val name = if (uri.scheme == ContentResolver.SCHEME_FILE) uri.lastPathSegment
    else contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
        ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
    val cleaned = name.orEmpty().replace(Regex("[/\\\\:*?\"<>|\\p{Cntrl}]"), "_").trim().trimStart('.')
    return cleaned.ifEmpty { "shared-file" }
}

/**
 * Copy a picked file into the app's cache under its own name, in a directory of
 * its own, so the core can read it as a path. Delete [File.parentFile] when done.
 */
fun Context.copyToCache(uri: Uri): File {
    val directory = File(cacheDir, "picked/${UUID.randomUUID()}")
    check(directory.mkdirs()) { "The app could not create a cache directory." }
    val target = File(directory, displayName(uri))
    try {
        val input = contentResolver.openInputStream(uri) ?: error("The selected file could not be opened.")
        input.use { source -> target.outputStream().use(source::copyTo) }
    } catch (error: Exception) {
        directory.deleteRecursively()
        throw error
    }
    return target
}

/** Copy a file the app holds to a location the user picked with "Save as". */
fun Context.copyToUri(file: File, uri: Uri) {
    val output = contentResolver.openOutputStream(uri) ?: error("The location could not be opened.")
    output.use { target -> file.inputStream().use { it.copyTo(target) } }
}

fun Context.copyText(label: String, text: String) {
    val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
    clipboard.setPrimaryClip(ClipData.newPlainText(label, text))
}

fun Context.shareText(text: String) {
    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
    startActivity(Intent.createChooser(send, null))
}
