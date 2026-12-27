package dev.sharely.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import uniffi.sharely_ffi.qrCode

/** Light margin around a QR code, in modules, as scanners expect. */
private const val QUIET_ZONE = 4

/** [text] as a QR code, dark on white whatever the theme, so it scans. */
@Composable
fun QrImage(text: String) {
    val code = remember(text) { runCatching { qrCode(text) }.getOrNull() }
    if (code == null) {
        Text("This is too long for a QR code; copy or share it instead.", style = MaterialTheme.typography.bodySmall)
        return
    }
    Box(modifier = Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        Canvas(
            modifier = Modifier
                .size(260.dp)
                .background(Color.White),
        ) {
            val size = code.size.toInt()
            val module = this.size.minDimension / (size + 2 * QUIET_ZONE)
            for (y in 0 until size) {
                for (x in 0 until size) {
                    if (code.modules[y * size + x]) {
                        drawRect(
                            color = Color.Black,
                            topLeft = Offset((x + QUIET_ZONE) * module, (y + QUIET_ZONE) * module),
                            // A hair larger, so neighbouring modules leave no seams.
                            size = Size(module + 0.5f, module + 0.5f),
                        )
                    }
                }
            }
        }
    }
}
