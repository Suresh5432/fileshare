package dev.sharely.android

import android.content.Context
import android.net.Uri
import android.net.wifi.WifiManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import uniffi.sharely_ffi.PeerInfo
import java.io.File
import java.security.SecureRandom

/** Direct transfer to a device on the same network, without the server. */
@Composable
fun NearbyScreen(sharely: Sharely) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var picked by remember { mutableStateOf<Uri?>(null) }
    var peers by remember { mutableStateOf<List<PeerInfo>>(emptyList()) }
    var selectedPeer by remember { mutableStateOf<String?>(null) }
    var received by remember { mutableStateOf<File?>(null) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        picked = uri
        state.show(if (uri == null) "No file selected." else "Chosen: ${context.displayName(uri)}. Find a device to send it to.")
    }
    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        val file = received ?: return@rememberLauncherForActivityResult
        if (uri != null) {
            scope.perform(state, "Saving…") {
                io { context.copyToUri(file, uri) }
                "Saved."
            }
        }
    }

    ScreenColumn {
        SectionTitle("Send to a nearby device")
        WideButton("Choose file", enabled = !state.busy) { picker.launch(arrayOf("*/*")) }
        WideButton("Find devices", enabled = !state.busy) {
            scope.perform(state, "Searching the local network…") {
                peers = io { context.withMulticastLock { sharely.client.discoverPeers(750u) } }
                selectedPeer = null
                if (peers.isEmpty()) "No devices found. On the other device, tap Receive and keep Sharely open."
                else "Choose a device below."
            }
        }
        peers.forEach { peer ->
            OutlinedButton(
                onClick = {
                    selectedPeer = peer.address
                    state.show("Selected ${peer.address}.")
                },
                enabled = !state.busy,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(if (selectedPeer == peer.address) "Selected: ${peer.address}" else peer.address)
            }
        }
        WideButton("Send", enabled = picked != null && selectedPeer != null && !state.busy) {
            val uri = picked ?: return@WideButton
            val address = selectedPeer ?: return@WideButton
            scope.perform(state, "Sending to $address…") {
                val summary = io {
                    val source = context.copyToCache(uri)
                    try {
                        val shareId = ByteArray(16).also(SecureRandom()::nextBytes)
                        sharely.client.sendFile(source.absolutePath, CHUNK_SIZE, shareId, address)
                    } finally {
                        source.parentFile?.deleteRecursively()
                    }
                }
                "Sent ${summary.chunkCount} chunks.\nReceiver fingerprint: ${summary.peerFingerprint}"
            }
        }

        SectionTitle("Receive")
        WideButton("Receive from a nearby device", enabled = !state.busy) {
            scope.perform(state, "Waiting for a sender on the local network…") {
                val directory = File(context.filesDir, "received")
                val summary = io {
                    check(directory.isDirectory || directory.mkdirs()) { "Could not create the received-files folder." }
                    val deviceId = ByteArray(16).also(SecureRandom()::nextBytes)
                    context.withMulticastLock { sharely.client.receiveFile(directory.absolutePath, deviceId) }
                }
                received = File(directory, "share-${summary.shareId.toHex()}")
                "Received ${summary.chunkCount} chunks.\nSender fingerprint: ${summary.peerFingerprint}"
            }
        }
        received?.let {
            WideButton("Save received file…", enabled = !state.busy) { saver.launch("sharely-file") }
        }
        StatusLine(state)
    }
}

private fun <T> Context.withMulticastLock(block: () -> T): T {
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
