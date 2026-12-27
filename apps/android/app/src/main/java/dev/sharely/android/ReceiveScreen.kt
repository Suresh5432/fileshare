package dev.sharely.android

import android.Manifest
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlinx.coroutines.delay

private const val RETRY_MILLIS = 5_000L

/** While this screen is open, the phone is there for nearby devices to send to. */
@Composable
fun ReceiveScreen(sharely: Sharely, onClose: () -> Unit) {
    val context = LocalContext.current
    val vm: ReceiveViewModel = viewModel(factory = ReceiveViewModel.factory(context, sharely))
    val state = vm.state
    val waiting by TransferService.isWaiting.collectAsState()
    val requests by IncomingFiles.requests.collectAsState()
    val chats by Chats.list.collectAsState()
    // It only shows the progress outside the app, so receiving works without it too.
    val notifications = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}

    DisposableEffect(vm) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = vm.onTransferResult(intent)
        }
        context.registerTransferReceiver(receiver)
        onDispose {
            context.unregisterReceiver(receiver)
            TransferService.stopWaiting()
        }
    }
    LaunchedEffect(vm) {
        vm.look()
        if (Build.VERSION.SDK_INT >= 33) notifications.launch(Manifest.permission.POST_NOTIFICATIONS)
    }
    // Also after a change of the rule, which ends the wait.
    LaunchedEffect(state.knownOnly, waiting) {
        if (waiting) return@LaunchedEffect
        // Without Wi-Fi it ends at once each time, so not without a pause.
        if (state.isError) delay(RETRY_MILLIS)
        vm.listen()
    }

    StayLit(waiting || state.fetching)
    Column(Modifier.fillMaxSize()) {
        TopLine("Receive", onClose, close = true)
        Page {
            Column(Modifier.fillMaxWidth().card().padding(8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Radar(emptyList(), chats, looking = waiting, onPick = {})
            }
            Text(
                if (waiting) "Ready to receive" else "Getting ready…",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.align(Alignment.CenterHorizontally),
            )
            Hint("On the other phone, tap Send, pick files and tap your picture. Both need the same Wi-Fi.")
            ReceiveProgress(waiting || state.fetching)
            state.message?.let { Hint(it, state.isError) }

            requests.forEach { request ->
                InfoCard {
                    Text("${request.senderName} wants to send you a file", style = MaterialTheme.typography.titleMedium)
                    Text("It comes straight from their device over the internet.", style = MaterialTheme.typography.bodySmall)
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        Pill("Accept", enabled = !state.fetching) { vm.accept(request) }
                        Pill("Not now", strong = false) { vm.decline(request) }
                    }
                }
            }
            if (state.inbox.isNotEmpty()) {
                Heading("Waiting for you")
                RowsCard(state.inbox) { entry ->
                    CardRow(
                        "From ${entry.senderName ?: "an unknown device"}",
                        formatBytes(entry.sizeBytes) + if (entry.senderName == null) " · Add the sender as a contact first" else "",
                        start = { KindBadge(Kind.FILES) },
                    ) { Pill("Save", strong = false, enabled = !state.fetching && entry.senderName != null) { vm.fetch(entry) } }
                }
            }
            if (state.arrived.isNotEmpty()) {
                Heading("Just arrived")
                RowsCard(state.arrived) { one ->
                    CardRow(
                        one.name, "From ${one.from} · ${formatBytes(one.file.length().toULong())}",
                        onClick = { context.openReceived(one.file, one.name) },
                        start = { KindBadge(Kind.of(one.mediaType)) },
                    ) { Pill("Open", strong = false) { context.openReceived(one.file, one.name) } }
                }
                if (Build.VERSION.SDK_INT >= 29) Hint("Saved in Downloads, in the folder Sharely")
            }

            state.stranger?.let { stranger ->
                InfoCard {
                    Text("Do you know who sent it?", style = MaterialTheme.typography.titleMedium)
                    Text("Check that the other device shows the same code. Then you can save them as a contact:")
                    Text(stranger.fingerprint, fontWeight = FontWeight.Bold)
                    OutlinedTextField(state.strangerName, vm::setStrangerName, label = { Text("Their name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    Row {
                        TextButton(enabled = state.strangerName.isNotBlank(), onClick = { vm.saveStranger() }) { Text("Codes match, save") }
                        TextButton(onClick = vm::forgetStranger) { Text("Not now") }
                    }
                }
            }

            Column(Modifier.fillMaxWidth().card()) {
                CardRow(
                    "Only from people I know",
                    if (state.knownOnly) "Your devices, friends and contacts" else "Anyone on this Wi-Fi can send to you now",
                    isError = !state.knownOnly,
                    start = { Badge(Icons.People, Tint.green, MaterialTheme.shapes.extraSmall, tint = Tint.greenInk) },
                ) { Switch(checked = state.knownOnly, onCheckedChange = vm::setKnownOnly) }
            }
        }
    }
}

/** Show a received file in the app the phone has for it. */
fun Context.openReceived(file: java.io.File, name: String) {
    runCatching { viewFile(ReceivedFile(file, mediaTypeOf(name), name)) }.onFailure {
        toast(
            if (Build.VERSION.SDK_INT >= 29) "No app on this phone opens this file. It is in Downloads, in the folder Sharely."
            else "No app on this phone opens this file.",
        )
    }
}
