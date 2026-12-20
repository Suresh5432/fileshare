package dev.sharely.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.platform.LocalContext

/**
 * While [active], shows the running receive's progress in [state]'s status line
 * and offers to cancel it. The result still arrives as `TransferService.ACTION_RESULT`.
 */
@Composable
fun ReceiveProgress(state: ActionState, active: Boolean) {
    val context = LocalContext.current
    DisposableEffect(active) {
        if (!active) {
            state.progress = null
            return@DisposableEffect onDispose {}
        }
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action != TransferService.ACTION_PROGRESS) return
                state.progress = intent.getIntExtra(TransferService.EXTRA_PERCENT, 0) / 100f
                intent.getStringExtra(TransferService.EXTRA_TEXT)?.let { state.show(it) }
            }
        }
        val filter = IntentFilter(TransferService.ACTION_PROGRESS)
        @Suppress("DEPRECATION")
        if (Build.VERSION.SDK_INT >= 33) context.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        else context.registerReceiver(receiver, filter)
        onDispose {
            context.unregisterReceiver(receiver)
            state.progress = null
        }
    }
    if (active) {
        TextButton(onClick = {
            TransferService.cancel(context)
            state.show("Cancelling…")
        }) { Text("Cancel receive") }
    }
}
