package dev.sharely.android

import android.content.Context
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.SystemClock
import android.provider.OpenableColumns
import java.io.File
import java.security.SecureRandom
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.RecipientGroupInfo
import uniffi.sharely_ffi.SharelyClient
import uniffi.sharely_ffi.SharelyException
import uniffi.sharely_ffi.TransferListener
import uniffi.sharely_ffi.TransferProgress
import uniffi.sharely_ffi.TransferWatch

/** A file the user picked, wherever it is. */
data class PickedFile(val uri: Uri, val name: String, val size: Long, val type: String)

/** What a document provider or the photo library says about [uri]. */
fun Context.pickedFile(uri: Uri): PickedFile {
    val size = runCatching {
        contentResolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)
            ?.use { if (it.moveToFirst() && !it.isNull(0)) it.getLong(0) else null }
    }.getOrNull()
    return PickedFile(uri, displayName(uri), size ?: 0L, contentResolver.getType(uri) ?: "application/octet-stream")
}

/** Who a file goes to, and which way. */
sealed interface Receiver {
    val name: String
    val avatar: UShort? get() = null

    /** The same for the same receiver, however often it is looked up. */
    val id: String

    /** A device on this network that waits for files. [device] is what it calls itself while it waits. */
    data class Nearby(
        override val name: String,
        override val avatar: UShort?,
        val device: ByteArray,
        val address: String,
        val trust: Trust,
    ) : Receiver { override val id get() = "nearby-${device.toHex()}" }

    /** A browser or phone that was met through the server, on this network or by a code. */
    data class InRoom(override val name: String, override val avatar: UShort?, val peer: String, val known: Boolean) : Receiver { override val id get() = "room-$peer" }

    /** A friend or a group; it shows in their chat. */
    data class InChat(override val name: String, override val avatar: UShort?, val key: String) : Receiver { override val id get() = "chat-$key" }
    data class ToContact(val contact: ContactInfo) : Receiver {
        override val name get() = contact.name
        override val id get() = "contact-${contact.contactId.toHex()}"
    }

    data class ToContacts(val group: RecipientGroupInfo) : Receiver {
        override val name get() = group.name
        override val id get() = "contacts-${group.groupId.toHex()}"
    }

    data object MyDevices : Receiver {
        override val name get() = "My other devices"
        override val id get() = "mine"
    }

    /** Straight to one device over the internet, past the server. */
    data class Direct(override val name: String, val device: ByteArray) : Receiver { override val id get() = "direct-${device.toHex()}" }
}

/** A device that nobody can vouch for. */
val Receiver.isStranger get() = this is Receiver.Nearby && trust == Trust.Anyone || this is Receiver.InRoom && !known

/** Whom a nearby device has to prove to be. */
sealed interface Trust {
    data object Mine : Trust
    data class Contact(val id: ByteArray) : Trust
    data object Anyone : Trust
}

enum class Stage { WAITING, SENDING, SENT, FAILED, STOPPED }

/** One file for one receiver. */
data class OutgoingFile(
    val id: Int,
    val file: PickedFile,
    val to: Receiver,
    /** When it was asked for, in milliseconds. */
    val at: Long = System.currentTimeMillis(),
    val stage: Stage = Stage.WAITING,
    val done: Long = 0,
    val note: String? = null,
) {
    val fraction: Float get() = if (stage == Stage.SENT) 1f else if (file.size <= 0) 0f else (done.toFloat() / file.size).coerceIn(0f, 1f)
}

/** Never without files. Those of one receiver go before those of the next. */
data class Sending(
    val files: List<OutgoingFile>,
    val bytesPerSecond: Long = 0,
    val running: Boolean = true,
    /** Whether the file that is on its way is held back. */
    val paused: Boolean = false,
) {
    val people get() = files.map { it.to }.distinctBy { it.id }

    /** Whose turn it is, or was last. */
    val to: Receiver get() = (files.firstOrNull { it.stage == Stage.SENDING } ?: files.firstOrNull { it.stage == Stage.WAITING } ?: files.last()).to
    val sent get() = files.count { it.stage == Stage.SENT }
    val failed get() = files.count { it.stage == Stage.FAILED }
    val total get() = files.sumOf { it.file.size }
    val done get() = files.sumOf { if (it.stage == Stage.SENT) it.file.size else it.done }
}

/**
 * The files being sent now. They go one after another in [TransferService], so they carry on
 * when the user leaves the app.
 */
object Outgoing {
    private val current = MutableStateFlow<Sending?>(null)
    val sending: StateFlow<Sending?> = current
    private var watch: TransferWatch? = null
    private var meter: Meter? = null

    /** How long to look for a nearby device again: it makes ready anew after each file. */
    private const val LOOK_AGAIN_MILLIS = 12_000L

    /** False if something is still on its way. */
    @Synchronized
    fun start(context: Context, files: List<PickedFile>, to: Receiver): Boolean = start(context, files, listOf(to))

    @Synchronized
    fun start(context: Context, files: List<PickedFile>, to: List<Receiver>): Boolean {
        if (files.isEmpty() || to.isEmpty() || current.value?.running == true) return false
        current.value = Sending(to.flatMap { one -> files.map { it to one } }.mapIndexed { at, (file, one) -> OutgoingFile(at, file, one) })
        TransferService.start(context, TransferService.OP_SEND)
        return true
    }

    /** More files for everyone who gets some. */
    @Synchronized
    fun add(context: Context, files: List<PickedFile>) {
        val now = current.value ?: return
        more(context, now, now.people.flatMap { to -> files.map { it to to } })
    }

    /** The same files for one more receiver. False if [to] gets them already. */
    @Synchronized
    fun invite(context: Context, to: Receiver): Boolean {
        val now = current.value ?: return false
        if (now.people.any { it.id == to.id }) return false
        val wanted = now.files.filter { it.stage != Stage.STOPPED }.ifEmpty { now.files }
        more(context, now, wanted.map { it.file }.distinctBy { it.uri }.map { it to to })
        return true
    }

    private fun more(context: Context, now: Sending, files: List<Pair<PickedFile, Receiver>>) {
        val first = now.files.maxOf { it.id } + 1
        val new = files.mapIndexed { at, (file, to) -> OutgoingFile(first + at, file, to) }
        val order = (now.files + new).map { it.to.id }.distinct()
        current.value = now.copy(files = (now.files + new).sortedBy { order.indexOf(it.to.id) }, running = true)
        if (!now.running) TransferService.start(context, TransferService.OP_SEND)
    }

    @Synchronized
    fun retry(context: Context) {
        val now = current.value ?: return
        if (now.running) return
        current.value = now.copy(
            running = true,
            files = now.files.map { if (it.stage == Stage.FAILED || it.stage == Stage.STOPPED) OutgoingFile(it.id, it.file, it.to) else it },
        )
        TransferService.start(context, TransferService.OP_SEND)
    }

    @Synchronized
    fun stop(id: Int) {
        val file = current.value?.files?.firstOrNull { it.id == id } ?: return
        when (file.stage) {
            Stage.SENDING -> watch?.cancel()
            Stage.WAITING -> change(id) { it.copy(stage = Stage.STOPPED) }
            else -> Unit
        }
    }

    /** Hold the file that is on its way, or let it go on. */
    @Synchronized
    fun pause(on: Boolean) {
        if (current.value?.files?.any { it.stage == Stage.SENDING } != true) return
        watch?.setPaused(on)
        if (!on) meter?.rest()
        current.update { it?.copy(paused = on, bytesPerSecond = 0) }
    }

    @Synchronized
    fun stopAll() {
        current.update { now ->
            now?.copy(files = now.files.map { if (it.stage == Stage.WAITING) it.copy(stage = Stage.STOPPED) else it })
        }
        watch?.cancel()
    }

    private fun change(id: Int, what: (OutgoingFile) -> OutgoingFile) =
        current.update { now -> now?.copy(files = now.files.map { if (it.id == id) what(it) else it }) }

    /** The next file and a watch for it, or null when all is done. */
    @Synchronized
    private fun next(listener: Meter): Pair<OutgoingFile, TransferWatch>? {
        current.update { it?.copy(paused = false) }
        meter = listener
        val file = current.value?.files?.firstOrNull { it.stage == Stage.WAITING }
        if (file == null) {
            current.update { it?.copy(running = false, bytesPerSecond = 0) }
            return null
        }
        change(file.id) { it.copy(stage = Stage.SENDING) }
        return file to TransferWatch(listener).also { watch = it }
    }

    /** Send what waits. Blocks; for [TransferService], which shows what [tell] says. */
    fun run(context: Context, tell: (String, Int?) -> Unit) {
        val client = Sharely.get(context).client
        while (true) {
            val meter = Meter(tell)
            val (file, watch) = next(meter) ?: return
            meter.file = file
            tell("Sending ${file.file.name}", null)
            var stage = Stage.SENT
            var note: String? = null
            var copy: File? = null
            try {
                copy = context.copyToCache(file.file.uri)
                // A provider need not tell the size beforehand.
                if (file.file.size <= 0) copy.length().let { size -> change(file.id) { it.copy(file = it.file.copy(size = size)) } }
                note = send(context, client, copy, file.to, watch, meter)
            } catch (_: SharelyException.Cancelled) {
                stage = Stage.STOPPED
            } catch (error: Exception) {
                stage = if (watch.isCancelled()) Stage.STOPPED else Stage.FAILED
                val said = error.userMessage()
                note = if (file.to is Receiver.Nearby && "os error" in said) {
                    "Lost the connection to ${file.to.name}. Ask them to keep Receive open, then try again."
                } else {
                    said
                }
            } finally {
                copy?.parentFile?.deleteRecursively()
                // Not while a tap on Pause or Stop still uses it.
                synchronized(this) {
                    this.watch = null
                    watch.close()
                }
            }
            change(file.id) { it.copy(stage = stage, note = note.takeIf { _ -> stage != Stage.STOPPED }) }
        }
    }

    private fun send(context: Context, client: SharelyClient, copy: File, to: Receiver, watch: TransferWatch, listener: TransferListener): String? {
        val path = copy.absolutePath
        when (to) {
            is Receiver.Nearby -> sendNearby(context, client, path, to, watch)
            is Receiver.InRoom -> Rooms.sendAndWait(context, path, to.peer, watch, listener)
            is Receiver.InChat -> client.sendChatFile(to.key, path, CHUNK_SIZE, watch)
            is Receiver.Direct -> client.sendFileOverInternet(path, CHUNK_SIZE, to.device, INTERNET_WAIT_SECONDS.toUInt(), watch)
            else -> {
                val staging = File(context.filesDir, "mailbox-staging").also {
                    check(it.isDirectory || it.mkdirs()) { "Could not create the upload staging folder." }
                }.absolutePath
                when (to) {
                    is Receiver.ToContact -> client.sendToContactInBackground(path, CHUNK_SIZE, to.contact.contactId, staging)
                    is Receiver.ToContacts -> client.sendToGroupInBackground(path, CHUNK_SIZE, to.group.groupId, staging)
                    else -> client.sendToOwnDevicesInBackground(path, CHUNK_SIZE, staging)
                }
                return "Uploading in the background"
            }
        }
        return null
    }

    private fun sendNearby(context: Context, client: SharelyClient, path: String, to: Receiver.Nearby, watch: TransferWatch) {
        val share = ByteArray(16).also(SecureRandom()::nextBytes)
        fun sendTo(address: String) = when (val trust = to.trust) {
            Trust.Mine -> client.sendFileToOwnDevice(path, CHUNK_SIZE, share, address, watch)
            is Trust.Contact -> client.sendFileToContact(path, CHUNK_SIZE, share, address, trust.id, watch)
            Trust.Anyone -> client.sendFile(path, CHUNK_SIZE, share, address, watch)
        }
        if (current.value?.files?.none { it.to.id == to.id && it.stage == Stage.SENT } == true) {
            sendTo(to.address)
        } else {
            val until = SystemClock.elapsedRealtime() + LOOK_AGAIN_MILLIS
            var address: String? = null
            while (address == null && !watch.isCancelled() && SystemClock.elapsedRealtime() < until) {
                address = context.withMulticastLock { client.discoverPeers(400u) }
                    .firstOrNull { it.deviceId.contentEquals(to.device) }?.address
            }
            sendTo(address ?: error("${to.name} is no longer waiting for files. Ask them to tap Receive again."))
        }
    }

    /** Turns chunks into bytes and a speed, a few times a second. */
    private class Meter(private val tell: (String, Int?) -> Unit) : TransferListener {
        @Volatile var file: OutgoingFile? = null
        private var shown = 0L
        @Volatile private var since = 0L
        private var from = 0L

        /** The time it was held back does not count. */
        fun rest() {
            since = 0L
        }

        override fun progress(progress: TransferProgress) {
            val sending = file ?: return
            val now = SystemClock.elapsedRealtime()
            // What the other device had already took no time, so it does not count.
            if (since == 0L || progress.bytesDone.toLong() < from) {
                since = now
                from = progress.bytesDone.toLong()
            }
            val last = progress.chunksDone == progress.chunkCount
            if (!last && now - shown < 200) return
            shown = now
            val done = progress.bytesDone.toLong()
            val speed = if (now - since < 100) null else (done - from) * 1000 / (now - since)
            current.update { sent ->
                sent?.copy(
                    bytesPerSecond = if (sent.paused) 0 else speed ?: sent.bytesPerSecond,
                    files = sent.files.map { if (it.id == sending.id) it.copy(done = done.coerceAtMost(it.file.size)) else it },
                )
            }
            tell("Sending ${sending.file.name}", (progress.fraction * 100).toInt().coerceIn(0, 100))
        }
    }
}

/** Lets the phone hear answers from devices on the network while [block] runs. */
internal fun <T> Context.withMulticastLock(block: () -> T): T {
    val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
    val lock = wifi.createMulticastLock("sharely-discovery")
    lock.setReferenceCounted(false)
    lock.acquire()
    return try {
        block()
    } finally {
        lock.release()
    }
}
