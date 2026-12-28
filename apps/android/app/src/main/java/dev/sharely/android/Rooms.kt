package dev.sharely.android

import android.content.Context
import java.io.File
import kotlin.concurrent.thread
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.sharely_ffi.NearbyFileStatus
import uniffi.sharely_ffi.NearbyLink
import uniffi.sharely_ffi.NearbyPeer
import uniffi.sharely_ffi.NearbyRooms
import uniffi.sharely_ffi.NearbyState
import uniffi.sharely_ffi.NearbyVisibility
import uniffi.sharely_ffi.PeerInfo
import uniffi.sharely_ffi.TransferListener
import uniffi.sharely_ffi.TransferProgress
import uniffi.sharely_ffi.TransferWatch
import uniffi.sharely_ffi.newNearbyCode

/**
 * This phone among the browsers and phones that meet through the server: on the same network,
 * by a code, or in a connection where files go both ways. It is there while a screen or a
 * transfer needs it, and for as long as someone is connected.
 */
object Rooms {
    private val current = MutableStateFlow<NearbyState?>(null)
    val state: StateFlow<NearbyState?> = current

    /** Received files that could not be put in Downloads, by their id in the state. */
    private val unsaved = MutableStateFlow<Set<String>>(emptySet())
    val notSaved: StateFlow<Set<String>> = unsaved
    private var rooms: NearbyRooms? = null
    private var knownOnly = false
    private val users = mutableSetOf<Any>()

    /** The code of this phone, the same while the app runs. */
    private val own by lazy { newNearbyCode() }

    /** The code the user typed or scanned, to send to whoever has it. */
    val wanted = MutableStateFlow<String?>(null)

    /** Be there for as long as [user] is. With [receiving], this phone's own code leads to it. */
    @Synchronized
    fun enter(context: Context, user: Any, receiving: Boolean) {
        val sharely = Sharely.get(context)
        users += user
        if (sharely.serverUrl == null) return
        val code = if (receiving) own else wanted.value
        val now = rooms
        if (now != null && (knownOnly == sharely.receiveKnownDevicesOnly || connected)) {
            if (now.state().code != code) runCatching { now.useCode(code) }
            return
        }
        now?.stop()
        knownOnly = sharely.receiveKnownDevicesOnly
        val folder = File(context.filesDir, "received").absolutePath
        val seen = if (knownOnly) NearbyVisibility.CONTACTS else NearbyVisibility.EVERYONE
        val opened = runCatching { sharely.client.openNearby(seen, code, folder) }.getOrNull() ?: return
        rooms = opened
        follow(context.applicationContext, opened)
    }

    @Synchronized
    fun leave(user: Any) {
        users -= user
        closeIfIdle()
    }

    /** Send to whoever has this code, or with none only to who is near. */
    @Synchronized
    fun seek(code: String?) {
        wanted.value = code
        runCatching { rooms?.useCode(code) }
    }

    private val connected get() = current.value?.connection != null
    private val busy get() = current.value?.files.orEmpty().any { it.status == NearbyFileStatus.WAITING || it.status == NearbyFileStatus.MOVING }

    @Synchronized
    private fun closeIfIdle() {
        if (users.isNotEmpty() || connected || busy || current.value?.joining == true) return
        rooms?.stop()
        rooms = null
        wanted.value = null
        current.value = null
    }

    private fun follow(context: Context, rooms: NearbyRooms) = thread(name = "rooms") {
        val seen = mutableSetOf<String>()
        var version = 0UL
        var word = 0UL
        while (this.rooms === rooms) {
            val now = runCatching { rooms.nextState(version, 5_000u) }.getOrNull() ?: break
            if (this.rooms !== rooms) break
            version = now.version
            for (file in now.files.filter { !it.sent && it.status == NearbyFileStatus.DONE && seen.add(it.id) }) {
                val saved = runCatching { context.addToDownloads(File(file.path), mediaTypeOf(file.fileName)) }.isSuccess
                if (!saved) unsaved.value += file.id
                val tell = Bell.fileCame(context, file.fileName, "From ${file.who}" + if (saved) ", saved in Downloads" else "")
                if (tell && !IncomingFiles.appVisible) IncomingFiles.tellSaved(context, file.id, file.fileName, "From ${file.who}")
            }
            for (file in now.files.filter { it.sent && it.status == NearbyFileStatus.DONE && seen.add(it.id) }) forget(context, file.path)
            current.value = now
            if (now.wordNumber != word) {
                word = now.wordNumber
                context.mainExecutor().execute { context.toast(now.word) }
            }
            closeIfIdle()
        }
    }

    private fun Context.mainExecutor() = androidx.core.content.ContextCompat.getMainExecutor(this)

    /** A copy made only to be sent. */
    private fun forget(context: Context, path: String) {
        val folder = File(path).parentFile ?: return
        if (folder.path.startsWith(context.cacheDir.path)) folder.deleteRecursively()
    }

    fun accept(offer: String) = rooms?.accept(offer) ?: false
    fun decline(offer: String) = rooms?.decline(offer)
    fun connect(peer: String) = rooms?.connect(peer)
    fun disconnect(peer: String) = rooms?.disconnect(peer)
    fun join(id: String) = rooms?.joinConnection(id) ?: error("Sharely is not connected to its server yet. Try again.")
    fun part() = rooms?.leaveConnection()
    fun cancel(file: String) = rooms?.cancel(file)
    fun pause(file: String, on: Boolean) = rooms?.setPaused(file, on)
    fun again(file: String) = rooms?.sendAgain(file)

    /** Send to everyone connected. Blocks while the files are copied. */
    fun share(context: Context, files: List<PickedFile>) {
        val to = current.value?.peers.orEmpty().filter { it.link == NearbyLink.CONNECTED }
        check(to.isNotEmpty()) { "Nobody is connected any more." }
        for (file in files) for (peer in to) {
            // Each its own copy: they do not end at the same time.
            rooms?.send(peer.id, context.copyToCache(file.uri).absolutePath)
        }
    }

    /** Send one file and wait until it is there. Blocks; for [Outgoing]. */
    fun sendAndWait(context: Context, path: String, peer: String, watch: TransferWatch, listener: TransferListener) {
        enter(context, watch, receiving = false)
        try {
            val rooms = rooms ?: error("Sharely is not connected to its server.")
            val id = rooms.send(peer, path)
            var version = 0UL
            var held = false
            while (true) {
                val now = rooms.nextState(version, 300u)
                version = now.version
                if (watch.isCancelled()) rooms.cancel(id)
                if (watch.isPaused() != held && now.files.any { it.id == id && it.status == NearbyFileStatus.MOVING }) {
                    held = !held
                    rooms.setPaused(id, held)
                }
                val file = now.files.firstOrNull { it.id == id } ?: error("Nearby was turned off.")
                when (file.status) {
                    NearbyFileStatus.DONE -> return
                    NearbyFileStatus.FAILED, NearbyFileStatus.CANCELLED -> error(file.error ?: "The transfer was stopped.")
                    else -> if (file.doneBytes > 0u) {
                        val part = if (file.sizeBytes == 0UL) 1.0 else file.doneBytes.toDouble() / file.sizeBytes.toDouble()
                        listener.progress(TransferProgress((part * 1000).toUInt(), 1001u, file.doneBytes, file.sizeBytes, part))
                    }
                }
                check(now.status != uniffi.sharely_ffi.NearbyStatus.OFF) { "Nearby was turned off." }
            }
        } finally {
            leave(watch)
        }
    }
}

/** Whether a device that was found on the Wi-Fi itself is this one too: that way is faster. */
fun PeerInfo.isSame(other: NearbyPeer): Boolean {
    val name = name ?: saidName ?: return false
    return name == other.name || name == other.username || "$name (you)" == other.name || name == "${other.name} (${other.device})"
}
