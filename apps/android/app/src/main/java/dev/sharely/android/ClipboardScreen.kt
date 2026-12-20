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
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive

/**
 * Clipboard sync with the account's other devices. Android lets apps read the
 * clipboard only while they are in front, so copying out is a button, and items
 * from other devices are applied while this screen is open.
 */
@Composable
fun ClipboardScreen(sharely: Sharely) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var enabled by remember { mutableStateOf<Boolean?>(null) }
    var lastReceived by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(Unit) {
        enabled = runCatching { io { sharely.client.clipboardSyncEnabled() } }.getOrDefault(false)
    }

    LaunchedEffect(enabled) {
        if (enabled != true) return@LaunchedEffect
        while (isActive) {
            try {
                val clip = io { sharely.client.receiveClipboard(20uL) }
                if (clip != null && clip.mime.startsWith("text/")) {
                    val text = clip.data.toString(Charsets.UTF_8)
                    context.copyText("Sharely", text)
                    lastReceived = text
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                state.show(error.userMessage(), error = true)
                delay(10_000)
            }
        }
    }

    ScreenColumn {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
            Text("Sync the clipboard with my devices", modifier = Modifier.weight(1f))
            Spacer(Modifier.weight(0.05f))
            Switch(
                checked = enabled == true,
                enabled = enabled != null && !state.busy,
                onCheckedChange = { on ->
                    scope.perform(state, if (on) "Turning on…" else "Turning off…") {
                        io {
                            sharely.client.setClipboardSync(on)
                            // Nothing copied earlier should linger on the server.
                            if (!on && sharely.serverUrl != null) sharely.client.clearServerClipboard()
                        }
                        enabled = on
                        if (on) "On. Keep this screen open to receive." else "Off."
                    }
                },
            )
        }
        Text(
            "Items are end-to-end encrypted, go only to your own devices and are deleted from the server after 10 minutes.",
            style = MaterialTheme.typography.bodySmall,
        )
        WideButton("Send what I copied", enabled = enabled == true && !state.busy, state = state) {
            val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            val text = clipboard.primaryClip
                ?.takeIf { it.itemCount > 0 }
                ?.getItemAt(0)
                ?.coerceToText(context)
                ?.toString()
            if (text.isNullOrEmpty()) {
                state.show("The clipboard has no text.", error = true)
                return@WideButton
            }
            scope.perform(state, "Sending…") {
                io { sharely.client.sendClipboard("text/plain", text.toByteArray(Charsets.UTF_8)) }
                "Sent to your other devices."
            }
        }
        lastReceived?.let { text ->
            InfoCard {
                Text("Received and copied", style = MaterialTheme.typography.titleSmall)
                Text(if (text.length > 300) text.take(300) + "…" else text)
            }
        }
        StatusLine(state)
    }
}
