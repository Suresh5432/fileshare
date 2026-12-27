package dev.sharely.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.ContextCompat

/** How far the file is that [TransferService] receives now, and a way to stop it. */
@Composable
fun ReceiveProgress(active: Boolean) {
    val context = LocalContext.current
    var fraction by remember { mutableStateOf<Float?>(null) }
    var text by remember { mutableStateOf("") }
    DisposableEffect(active) {
        fraction = null
        if (!active) return@DisposableEffect onDispose {}
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                fraction = if (intent.action == TransferService.ACTION_PROGRESS) intent.getIntExtra(TransferService.EXTRA_PERCENT, 0) / 100f else null
                text = intent.getStringExtra(TransferService.EXTRA_TEXT).orEmpty()
            }
        }
        val filter = IntentFilter(TransferService.ACTION_PROGRESS).apply { addAction(TransferService.ACTION_RESULT) }
        ContextCompat.registerReceiver(context, receiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
        onDispose { context.unregisterReceiver(receiver) }
    }
    val known = fraction ?: return
    Column(Modifier.fillMaxWidth().card()) {
        CardRow("Receiving", text, progress = known, start = { Badge(Icons.Receive, Tint.green, MaterialTheme.shapes.extraSmall, tint = Tint.greenInk) }) {
            IconAction(Icons.Close, "Stop receiving", { TransferService.cancel(context) })
        }
    }
}
