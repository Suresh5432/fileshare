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
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.compose.ui.Alignment
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import kotlinx.coroutines.launch
import androidx.compose.ui.platform.LocalContext
import java.io.File

/** Direct transfer to a device on the same network, without the server. */
@Composable
fun NearbyScreen(sharely: Sharely, incomingFile: Uri? = null) {
    val context = LocalContext.current
    val vm: NearbyViewModel = viewModel(key = "nearby", factory = NearbyViewModel.factory(context, sharely))
    val state = vm.state

    LaunchedEffect(vm) { vm.load() }
    LaunchedEffect(incomingFile) { vm.setPicked(incomingFile) }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        vm.setPicked(uri)
        vm.show(if (uri == null) "No file selected." else "Chosen: ${context.displayName(uri)}. Find a device to send it to.")
    }
    LaunchedEffect(incomingFile) {
        if (incomingFile != null) {
            vm.show("Shared from another app: ${context.displayName(incomingFile)}. Find a nearby device to send it.")
        }
    }
    val scope = rememberCoroutineScope()
    val saver = rememberLauncherForActivityResult(SaveReceivedFile()) { uri ->
        val file = state.received?.file ?: return@rememberLauncherForActivityResult
        if (uri != null) scope.launch {
            runCatching { io { context.copyToUri(file, uri) } }
                .onSuccess { vm.show("Saved.") }
                .onFailure { vm.show(it.userMessage(), true) }
        }
    }
    fun startNearbyReceive() {
        vm.startNearbyReceive()
        TransferService.start(context, TransferService.OP_NEARBY, state.knownOnly)
    }
    val notificationPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) startNearbyReceive()
        else vm.show("Allow notifications so Sharely can show transfer progress while receiving.", error = true)
    }

    DisposableEffect(Unit) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action != TransferService.ACTION_RESULT ||
                    intent.getStringExtra(TransferService.EXTRA_OPERATION) != TransferService.OP_NEARBY
                ) return
                val error = intent.getStringExtra(TransferService.EXTRA_ERROR)
                if (error != null) {
                    vm.failReceive(error, intent.getBooleanExtra(TransferService.EXTRA_CANCELLED, false))
                    return
                }
                val path = intent.getStringExtra(TransferService.EXTRA_FILE) ?: return
                val summary = intent.toShareSummary() ?: return
                vm.receive(ReceivedFile(File(path), summary.mediaType), summary)
            }
        }
        context.registerTransferReceiver(receiver)
        onDispose { context.unregisterReceiver(receiver) }
    }

    ScreenColumn {
        SectionTitle("Send to a nearby device")
        WideButton("Choose file", enabled = !state.busy) { picker.launch(arrayOf("*/*")) }
        Text("Send to:", style = MaterialTheme.typography.titleSmall)
        if (state.hasAccount) TargetRow("My other devices", state.target == NearbyTarget.Own) { vm.setTarget(NearbyTarget.Own) }
        state.contacts.forEach { contact ->
            val chosen = (state.target as? NearbyTarget.ToContact)?.contact?.contactId?.contentEquals(contact.contactId) == true
            TargetRow(contact.name, chosen) { vm.setTarget(NearbyTarget.ToContact(contact)) }
        }
        TargetRow("Anyone (not checked)", state.target == NearbyTarget.Anyone) { vm.setTarget(NearbyTarget.Anyone) }
        if (state.target == NearbyTarget.Anyone) {
            Text(
                "The file goes to whichever device answers at that address. Compare the fingerprint afterwards, or add the person as a contact first.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
            )
        }
        WideButton("Find devices", enabled = !state.busy) {
            vm.discover(context)
        }
        // Tapping a face picks that device, and sends if a file is chosen.
        Radar(state.peers, state.selectedPeer, looking = state.busy) { peer, label ->
            vm.select(peer, label)
            val uri = vm.state.picked
            val to = vm.state.target
            // To a stranger only with the button below, after what is said there.
            if (uri != null && to != null && peer.name != null && !state.busy) vm.send(uri, peer.address, to)
        }
        // Known devices first; they proved who they are to this search.
        state.peers.sortedBy { it.name == null }.forEach { peer ->
            val label = peer.name?.let { name -> if (peer.isOwnDevice) "$name (my device)" else name }
                ?: "Unknown device · ${peer.address}"
            OutlinedButton(
                onClick = {
                    vm.select(peer, label)
                },
                enabled = !state.busy,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(if (state.selectedPeer == peer.address) "Selected: $label" else label)
            }
        }
        WideButton(
            "Send",
            enabled = state.picked != null && state.selectedPeer != null && state.target != null && !state.busy,
        ) {
            val uri = state.picked ?: return@WideButton
            val address = state.selectedPeer ?: return@WideButton
            val to = state.target ?: return@WideButton
            vm.send(uri, address, to)
        }

        SectionTitle("Receive")
        Row(verticalAlignment = Alignment.CenterVertically) {
            Switch(checked = state.knownOnly, onCheckedChange = vm::setKnownOnly)
            Text("  Only from my devices and contacts")
        }
        if (!state.knownOnly) {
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
        state.received?.let {
            WideButton("Save ${it.file.name}…", enabled = !state.busy) { saver.launch(it) }
        }

        state.unknownPeer?.let { peer ->
            InfoCard {
                Text("Save this device as a contact?", style = MaterialTheme.typography.titleSmall)
                Text("Fingerprint: ${peer.peerFingerprint}", style = MaterialTheme.typography.bodySmall)
                Text("Check it matches the fingerprint on the other device's People tab.", style = MaterialTheme.typography.bodySmall)
                OutlinedTextField(
                    value = state.peerName,
                    onValueChange = vm::setPeerName,
                    label = { Text("Name") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Row {
                    TextButton(enabled = !state.busy && state.peerName.isNotBlank(), onClick = vm::saveUnknownPeer) { Text("Fingerprints match — save") }
                    TextButton(onClick = { vm.dismissUnknownPeer() }) { Text("Not now") }
                }
            }
        }
        ReceiveProgress(state.receiving)
        NearbyStatusLine(state)
    }
}

@Composable
private fun NearbyStatusLine(state: NearbyUiState) {
    // A receive shows its own progress.
    if (state.busy && !state.receiving) androidx.compose.material3.LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
    state.message?.let { message ->
        Text(message, color = if (state.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface)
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
