package dev.sharely.android

import android.content.Context
import android.content.BroadcastReceiver
import android.content.Intent
import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.net.Uri
import android.net.wifi.WifiManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import uniffi.sharely_ffi.ContactInfo
import uniffi.sharely_ffi.PeerInfo
import uniffi.sharely_ffi.ShareSummary
import java.io.File
import java.security.SecureRandom

/** Who a nearby send may go to; the other device must prove it is one of them. */
private sealed interface Target {
    data object Own : Target
    data class ToContact(val contact: ContactInfo) : Target
    data object Anyone : Target
}

/** Direct transfer to a device on the same network, without the server. */
@Composable
fun NearbyScreen(sharely: Sharely, incomingFile: Uri? = null) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var picked by remember(incomingFile) { mutableStateOf(incomingFile) }
    var peers by remember { mutableStateOf<List<PeerInfo>>(emptyList()) }
    var selectedPeer by remember { mutableStateOf<String?>(null) }
    var received by remember { mutableStateOf<ReceivedFile?>(null) }
    /** A receive is running in TransferService. */
    var receiving by remember { mutableStateOf(false) }
    var hasAccount by remember { mutableStateOf(false) }
    var contacts by remember { mutableStateOf<List<ContactInfo>>(emptyList()) }
    var target by remember { mutableStateOf<Target?>(null) }
    var knownOnly by remember { mutableStateOf(sharely.receiveKnownDevicesOnly) }
    /** A device met in an unchecked transfer, which can be saved as a contact. */
    var unknownPeer by remember { mutableStateOf<ShareSummary?>(null) }
    var peerName by remember { mutableStateOf("") }

    LaunchedEffect(Unit) {
        runCatching {
            val loaded = io { (sharely.client.ownAccount() != null) to sharely.client.listContacts() }
            hasAccount = loaded.first
            contacts = loaded.second
            target = when {
                hasAccount -> Target.Own
                contacts.isNotEmpty() -> Target.ToContact(contacts.first())
                else -> Target.Anyone
            }
        }.onFailure { state.show(it.userMessage(), error = true) }
    }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        picked = uri
        state.show(if (uri == null) "No file selected." else "Chosen: ${context.displayName(uri)}. Find a device to send it to.")
    }
    LaunchedEffect(incomingFile) {
        if (incomingFile != null) {
            state.show("Shared from another app: ${context.displayName(incomingFile)}. Find a nearby device to send it.")
        }
    }
    val saver = rememberLauncherForActivityResult(SaveReceivedFile()) { uri ->
        val file = received?.file ?: return@rememberLauncherForActivityResult
        if (uri != null) {
            scope.perform(state, "Saving…") {
                io { context.copyToUri(file, uri) }
                "Saved."
            }
        }
    }
    fun startNearbyReceive() {
        receiving = true
        state.busy = true
        state.show("Waiting for a sender on the local network…")
        TransferService.start(context, TransferService.OP_NEARBY, knownOnly)
    }
    val notificationPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) startNearbyReceive()
        else state.show("Allow notifications so Sharely can show transfer progress while receiving.", error = true)
    }

    fun outcome(summary: ShareSummary, verb: String, checked: Boolean): String {
        val who = summary.peerContactName ?: "the other device"
        if (!checked && summary.peerContactName == null) {
            unknownPeer = summary
            peerName = ""
        }
        return "$verb ${summary.chunkCount} chunks ($who).\nFingerprint: ${summary.peerFingerprint}"
    }

    DisposableEffect(Unit) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action != TransferService.ACTION_RESULT) return
                state.busy = false
                receiving = false
                val error = intent.getStringExtra(TransferService.EXTRA_ERROR)
                if (error != null) {
                    // A cancel the user asked for is not a failure.
                    state.show(error, error = !intent.getBooleanExtra(TransferService.EXTRA_CANCELLED, false))
                    return
                }
                val path = intent.getStringExtra(TransferService.EXTRA_FILE) ?: return
                val summary = intent.toShareSummary() ?: return
                received = ReceivedFile(File(path), summary.mediaType)
                state.show(outcome(summary, "Received", knownOnly))
            }
        }
        context.registerTransferReceiver(receiver)
        onDispose { context.unregisterReceiver(receiver) }
    }

    ScreenColumn {
        SectionTitle("Send to a nearby device")
        WideButton("Choose file", enabled = !state.busy) { picker.launch(arrayOf("*/*")) }
        Text("Send to:", style = MaterialTheme.typography.titleSmall)
        if (hasAccount) TargetRow("My other devices", target == Target.Own) { target = Target.Own }
        contacts.forEach { contact ->
            val chosen = (target as? Target.ToContact)?.contact?.contactId?.contentEquals(contact.contactId) == true
            TargetRow(contact.name, chosen) { target = Target.ToContact(contact) }
        }
        TargetRow("Anyone (not checked)", target == Target.Anyone) { target = Target.Anyone }
        if (target == Target.Anyone) {
            Text(
                "The file goes to whichever device answers at that address. Compare the fingerprint afterwards, or add the person as a contact first.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
            )
        }
        WideButton("Find devices", enabled = !state.busy) {
            scope.perform(state, "Searching the local network…") {
                peers = io { context.withMulticastLock { sharely.client.discoverPeers(750u) } }
                selectedPeer = null
                if (peers.isEmpty()) "No devices found. On the other device, tap Receive and keep Sharely open."
                else {
                    val named = peers.count { it.name != null }
                    "Found ${peers.size} device(s), $named of them yours or a contact's. Choose one below."
                }
            }
        }
        // Known devices first; they proved who they are to this search.
        peers.sortedBy { it.name == null }.forEach { peer ->
            val label = peer.name?.let { name -> if (peer.isOwnDevice) "$name (my device)" else name }
                ?: "Unknown device · ${peer.address}"
            OutlinedButton(
                onClick = {
                    selectedPeer = peer.address
                    // Send to whoever the device proved to be.
                    val contactId = peer.contactId
                    when {
                        peer.isOwnDevice && hasAccount -> target = Target.Own
                        contactId != null ->
                            contacts.firstOrNull { it.contactId.contentEquals(contactId) }?.let { target = Target.ToContact(it) }
                    }
                    state.show("Selected $label.")
                },
                enabled = !state.busy,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(if (selectedPeer == peer.address) "Selected: $label" else label)
            }
        }
        WideButton(
            "Send",
            enabled = picked != null && selectedPeer != null && target != null && !state.busy,
            state = state,
        ) {
            val uri = picked ?: return@WideButton
            val address = selectedPeer ?: return@WideButton
            val to = target ?: return@WideButton
            scope.perform(state, "Sending to $address…") {
                val summary = io {
                    val source = context.copyToCache(uri)
                    try {
                        val shareId = ByteArray(16).also(SecureRandom()::nextBytes)
                        when (to) {
                            Target.Own -> sharely.client.sendFileToOwnDevice(source.absolutePath, CHUNK_SIZE, shareId, address)
                            is Target.ToContact -> sharely.client.sendFileToContact(
                                source.absolutePath, CHUNK_SIZE, shareId, address, to.contact.contactId,
                            )
                            Target.Anyone -> sharely.client.sendFile(source.absolutePath, CHUNK_SIZE, shareId, address)
                        }
                    } finally {
                        source.parentFile?.deleteRecursively()
                    }
                }
                outcome(summary, "Sent", checked = to != Target.Anyone)
            }
        }

        SectionTitle("Receive")
        Row(verticalAlignment = Alignment.CenterVertically) {
            Switch(checked = knownOnly, onCheckedChange = {
                knownOnly = it
                sharely.receiveKnownDevicesOnly = it
            })
            Text("  Only from my devices and contacts")
        }
        if (!knownOnly) {
            Text(
                "Any device on this network can send you a file. Compare the fingerprint afterwards.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
            )
        }
        WideButton("Receive from a nearby device", enabled = !state.busy) {
            if (Build.VERSION.SDK_INT >= 33 &&
                ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
            ) notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
            else startNearbyReceive()
        }
        received?.let {
            WideButton("Save ${it.file.name}…", enabled = !state.busy) { saver.launch(it) }
        }

        unknownPeer?.let { peer ->
            InfoCard {
                Text("Save this device as a contact?", style = MaterialTheme.typography.titleSmall)
                Text("Fingerprint: ${peer.peerFingerprint}", style = MaterialTheme.typography.bodySmall)
                Text("Check it matches the fingerprint on the other device's People tab.", style = MaterialTheme.typography.bodySmall)
                OutlinedTextField(
                    value = peerName,
                    onValueChange = { peerName = it },
                    label = { Text("Name") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Row {
                    TextButton(enabled = !state.busy && peerName.isNotBlank(), onClick = {
                        scope.perform(state, "Saving…") {
                            val contact = io { sharely.client.savePeerAsContact(peer.peerDeviceId, peerName.trim(), true) }
                            contacts = io { sharely.client.listContacts() }
                            unknownPeer = null
                            "Saved ${contact.name} as a verified contact."
                        }
                    }) { Text("Fingerprints match — save") }
                    TextButton(onClick = { unknownPeer = null }) { Text("Not now") }
                }
            }
        }
        StatusLine(state)
        ReceiveProgress(state, receiving)
    }
}

@Composable
private fun TargetRow(label: String, selected: Boolean, onSelect: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        RadioButton(selected = selected, onClick = onSelect)
        Text(label)
    }
}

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
