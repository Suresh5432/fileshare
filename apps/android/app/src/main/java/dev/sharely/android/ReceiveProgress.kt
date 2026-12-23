package dev.sharely.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext

/**
 * While [active], shows how far the transfer running in `TransferService` is, if it
 * tells, and offers to cancel it. The result still arrives as `TransferService.ACTION_RESULT`.
 */
@Composable
fun ReceiveProgress(active: Boolean, cancelLabel: String = "Cancel receive") {
    val context = LocalContext.current
    var fraction by remember { mutableStateOf<Float?>(null) }
    var text by remember { mutableStateOf<String?>(null) }
    var cancelling by remember { mutableStateOf(false) }
    DisposableEffect(active) {
        fraction = null
        text = null
        cancelling = false
        if (!active) return@DisposableEffect onDispose {}
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action != TransferService.ACTION_PROGRESS) return
                fraction = intent.getIntExtra(TransferService.EXTRA_PERCENT, 0) / 100f
                text = intent.getStringExtra(TransferService.EXTRA_TEXT)
            }
        }
        val filter = IntentFilter(TransferService.ACTION_PROGRESS)
        @Suppress("DEPRECATION")
        if (Build.VERSION.SDK_INT >= 33) context.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        else context.registerReceiver(receiver, filter)
        onDispose { context.unregisterReceiver(receiver) }
    }
    if (!active) return
    val known = fraction
    if (known != null) LinearProgressIndicator(progress = { known }, modifier = Modifier.fillMaxWidth())
    else LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
    text?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
    TextButton(enabled = !cancelling, onClick = {
        cancelling = true
        TransferService.cancel(context)
    }) { Text(if (cancelling) "Cancelling…" else cancelLabel) }
}
