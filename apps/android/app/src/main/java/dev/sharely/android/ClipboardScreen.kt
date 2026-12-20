package dev.sharely.android

import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.viewmodel.compose.viewModel

/** Clipboard sync with other devices while this screen is in the foreground. */
@Composable
fun ClipboardScreen(sharely: Sharely) {
    val context = LocalContext.current
    val clipboardViewModel: ClipboardViewModel = viewModel(
        factory = ClipboardViewModel.factory(sharely),
    )
    val state = clipboardViewModel.state

    LaunchedEffect(clipboardViewModel) { clipboardViewModel.load() }
    LaunchedEffect(state.enabled) {
        if (state.enabled == true) clipboardViewModel.receiveWhileVisible()
    }
    LaunchedEffect(state.receivedSeq) {
        val text = state.pendingText ?: return@LaunchedEffect
        context.copyText("Sharely", text)
        clipboardViewModel.consumeReceived()
    }

    ScreenColumn {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
            Text("Sync the clipboard with my devices", modifier = Modifier.weight(1f))
            Spacer(Modifier.weight(0.05f))
            Switch(
                checked = state.enabled == true,
                enabled = state.enabled != null && !state.busy,
                onCheckedChange = clipboardViewModel::setEnabled,
            )
        }
        Text(
            "Items are end-to-end encrypted, go only to your own devices and are deleted from the server after 10 minutes.",
            style = MaterialTheme.typography.bodySmall,
        )
        WideButton("Send what I copied", enabled = state.enabled == true && !state.busy) {
            val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            val text = clipboard.primaryClip
                ?.takeIf { it.itemCount > 0 }
                ?.getItemAt(0)
                ?.coerceToText(context)
                ?.toString()
            if (text.isNullOrEmpty()) clipboardViewModel.showMessage("The clipboard has no text.", error = true)
            else clipboardViewModel.send(text)
        }
        state.lastReceivedText?.let { text ->
            InfoCard {
                Text("Received and copied", style = MaterialTheme.typography.titleSmall)
                Text(if (text.length > 300) text.take(300) + "…" else text)
            }
        }
        state.message?.let { message ->
            Text(
                message,
                color = if (state.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
