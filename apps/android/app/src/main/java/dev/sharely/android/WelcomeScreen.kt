package dev.sharely.android

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable

@Composable
fun WelcomeScreen(onContinue: () -> Unit) {
    ScreenColumn {
        SectionTitle("Welcome to Sharely")
        Text("Move files directly between nearby devices, or send them through your account inbox when a device is offline.")
        InfoCard {
            Text("Nearby", style = MaterialTheme.typography.titleSmall)
            Text("Choose a file, find a device on the same network, and send. Receiving works while Sharely is open and can continue with a transfer notification.")
        }
        InfoCard {
            Text("Inbox", style = MaterialTheme.typography.titleSmall)
            Text("Send to a contact or group when they are not nearby. Received files stay private to Sharely until you save a copy.")
        }
        InfoCard {
            Text("Free plan", style = MaterialTheme.typography.titleSmall)
            Text("Server-backed sharing has limits: mailbox shares up to 2 GB, 5 GB active mailbox quota, 10 recipients per share, and 3 active links up to 2 GB each. Nearby LAN transfers do not use the server quota.")
        }
        InfoCard {
            Text("Check who receives your files", style = MaterialTheme.typography.titleSmall)
            Text("Send to your devices or a contact when possible. For an unchecked nearby transfer, compare the fingerprint shown after the transfer.")
        }
        WideButton("Get started", onClick = onContinue)
    }
}
