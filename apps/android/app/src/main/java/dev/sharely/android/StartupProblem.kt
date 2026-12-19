package dev.sharely.android

import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue

/**
 * Shown instead of the tabs when the client cannot open, usually because the
 * keystore key that seals this device's keys is gone. Offers to start over.
 */
@Composable
fun StartupProblem(message: String, onErase: () -> Unit) {
    var confirming by remember { mutableStateOf(false) }
    ScreenColumn {
        SectionTitle("Sharely cannot open")
        Text(message)
        Text(
            "This device's keys are sealed by Android Keystore and could not be unlocked. " +
                "If the problem stays, you can start over as a new device.",
        )
        TextButton(onClick = { confirming = true }) { Text("Start over as a new device…") }
    }
    if (confirming) {
        ConfirmDialog(
            title = "Start over?",
            text = "This erases this device's keys, contacts, received files, notes and settings. " +
                "Your account's other devices keep theirs. Join your account again from here " +
                "afterwards. It cannot be undone.",
            confirm = "Erase and start over",
            onConfirm = onErase,
            onDismiss = { confirming = false },
        )
    }
}
