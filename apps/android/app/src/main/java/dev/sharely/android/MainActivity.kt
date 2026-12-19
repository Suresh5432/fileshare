package dev.sharely.android

import android.content.Context
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.sharely_ffi.PeerInfo
import uniffi.sharely_ffi.SharelyClient
import java.io.File
import java.security.SecureRandom
import java.util.UUID

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    ShareScreen()
                }
            }
        }
    }

    @androidx.compose.runtime.Composable
    private fun ShareScreen() {
        var selectedUri by remember { mutableStateOf<Uri?>(null) }
        var peers by remember { mutableStateOf<List<PeerInfo>>(emptyList()) }
        var selectedPeer by remember { mutableStateOf<String?>(null) }
        var message by remember { mutableStateOf("Choose a file to send, or receive a file from a peer.") }
        var planMessage by remember { mutableStateOf("Plan: Free") }
        var isWorking by remember { mutableStateOf(false) }
        val scope = rememberCoroutineScope()
        val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) {
            selectedUri = it
            message = if (it == null) "No file selected." else "File selected. Discover a peer to send it."
        }

        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(24.dp)
                .verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.Top,
        ) {
            Text("Sharely", style = MaterialTheme.typography.headlineLarge)
            Spacer(Modifier.height(12.dp))
            Text(message, style = MaterialTheme.typography.bodyLarge)
            Spacer(Modifier.height(24.dp))
            Button(
                onClick = { picker.launch(arrayOf("*/*")) },
                enabled = !isWorking,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text("Choose file")
            }
            Spacer(Modifier.height(12.dp))
            Button(
                onClick = {
                    isWorking = true
                    message = "Searching the local network…"
                    scope.launch {
                        try {
                            peers = withContext(Dispatchers.IO) { discoverPeers() }
                            selectedPeer = null
                            message = if (peers.isEmpty()) {
                                "No peers found. On the other phone, tap Receive and keep Sharely open."
                            } else {
                                "Choose a discovered peer below."
                            }
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Exception) {
                            message = "Peer discovery failed: ${error.message ?: "unknown error"}"
                        } finally {
                            isWorking = false
                        }
                    }
                },
                enabled = !isWorking,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text("Discover peers")
            }
            peers.forEach { peer ->
                Spacer(Modifier.height(8.dp))
                OutlinedButton(
                    onClick = {
                        selectedPeer = peer.address
                        message = "Selected peer ${peer.address}."
                    },
                    enabled = !isWorking,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        if (selectedPeer == peer.address) "Selected: ${peer.address}"
                        else "Peer: ${peer.address}"
                    )
                }
            }
            Spacer(Modifier.height(12.dp))
            Button(
                onClick = {
                    val uri = selectedUri ?: return@Button
                    val address = selectedPeer ?: return@Button
                    isWorking = true
                    message = "Sending file to $address…"
                    scope.launch {
                        try {
                            val summary = withContext(Dispatchers.IO) { sendFile(uri, address) }
                            message = "Transfer complete: ${summary.chunkCount} chunks.\nShare ID: ${summary.shareId.toHex()}\nReceiver fingerprint: ${summary.peerFingerprint}"
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Exception) {
                            message = "Could not send file: ${error.message ?: "unknown error"}"
                        } finally {
                            isWorking = false
                        }
                    }
                },
                enabled = selectedUri != null && selectedPeer != null && !isWorking,
                modifier = Modifier.fillMaxWidth(),
            ) {
                if (isWorking) {
                    CircularProgressIndicator()
                } else {
                    Text("Send file")
                }
            }
            Spacer(Modifier.height(12.dp))
            OutlinedButton(
                onClick = {
                    isWorking = true
                    message = "Waiting for a sender on the local network…"
                    scope.launch {
                        try {
                            val (summary, output) = withContext(Dispatchers.IO) { receiveFile() }
                            message = "Received ${summary.chunkCount} chunks.\nSaved to ${output.absolutePath}\nSender fingerprint: ${summary.peerFingerprint}"
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Exception) {
                            message = "Could not receive file: ${error.message ?: "unknown error"}"
                        } finally {
                            isWorking = false
                        }
                    }
                },
                enabled = !isWorking,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text("Receive file")
            }
            if (isWorking) {
                Spacer(Modifier.height(12.dp))
                CircularProgressIndicator()
            }
            Spacer(Modifier.height(12.dp))
            OutlinedButton(
                onClick = {
                    val accountId = deviceAccountId()
                    SharelyClient(databasePath()).use { client ->
                        planMessage = client.getEntitlement(accountId)?.let {
                            "Plan: ${it.planId}\nMailbox: ${it.mailboxQuotaBytes / 1_073_741_824uL} GB"
                        } ?: "Plan: Free\nMailbox: 5 GB"
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text("Plan")
            }
            Spacer(Modifier.height(8.dp))
            Text(planMessage)
        }
    }

    private fun discoverPeers(): List<PeerInfo> {
        return withMulticastLock {
            SharelyClient(databasePath()).use { it.discoverPeers(750u) }
        }
    }

    private fun <T> withMulticastLock(block: () -> T): T {
        val wifi = getSystemService(Context.WIFI_SERVICE) as WifiManager
        val multicastLock = wifi.createMulticastLock("sharely-discovery")
        multicastLock.setReferenceCounted(false)
        multicastLock.acquire()
        return try {
            block()
        } finally {
            multicastLock.release()
        }
    }

    private fun sendFile(uri: Uri, peerAddress: String): uniffi.sharely_ffi.ShareSummary {
        val source = copyToPrivateStorage(uri)
        val shareId = ByteArray(16).also(SecureRandom()::nextBytes)
        return try {
            SharelyClient(databasePath()).use {
                it.sendFile(source.absolutePath, 1_048_576u, shareId, peerAddress)
            }
        } finally {
            source.delete()
        }
    }

    private fun receiveFile(): Pair<uniffi.sharely_ffi.ShareSummary, File> {
        val outputDirectory = File(filesDir, "received")
        check(outputDirectory.isDirectory || outputDirectory.mkdirs()) {
            "The app could not create its received-files directory."
        }
        val deviceId = ByteArray(16).also(SecureRandom()::nextBytes)
        val summary =
            withMulticastLock {
                SharelyClient(databasePath()).use {
                    it.receiveFile(outputDirectory.absolutePath, deviceId)
                }
            }
        val output = File(outputDirectory, "share-${summary.shareId.toHex()}")
        return summary to output
    }

    private fun databasePath() = File(filesDir, "sharely.sqlite").absolutePath

    private fun deviceAccountId(): String {
        val preferences = getSharedPreferences("sharely", Context.MODE_PRIVATE)
        return preferences.getString("account_id", null) ?: UUID.randomUUID().toString().also { id ->
            preferences.edit().putString("account_id", id).apply()
        }
    }

    private fun ByteArray.toHex(): String =
        joinToString("") { byte -> "%02x".format(byte) }

    private fun copyToPrivateStorage(uri: Uri): File {
        val input = contentResolver.openInputStream(uri)
            ?: error("The selected file could not be opened.")
        val sourceDirectory = File(filesDir, "share-sources")
        check(sourceDirectory.isDirectory || sourceDirectory.mkdirs()) {
            "The app could not create its private share directory."
        }
        val target = File(sourceDirectory, "share-${UUID.randomUUID()}")
        try {
            input.use { source ->
                target.outputStream().use(source::copyTo)
            }
        } catch (error: Exception) {
            target.delete()
            throw error
        }
        return target
    }
}
