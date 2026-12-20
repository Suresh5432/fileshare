package dev.sharely.android

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.ContextCompat

@Composable
fun SettingsScreen(sharely: Sharely) {
    val context = LocalContext.current
    var knownOnly by remember { mutableStateOf(sharely.receiveKnownDevicesOnly) }
    var notificationsGranted by remember {
        mutableStateOf(
            Build.VERSION.SDK_INT < 33 || ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS,
            ) == PackageManager.PERMISSION_GRANTED,
        )
    }
    val notificationPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        notificationsGranted = it
    }

    ScreenColumn {
        SectionTitle("Settings")
        InfoCard {
            Text("Nearby receiving", style = MaterialTheme.typography.titleSmall)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Switch(checked = knownOnly, onCheckedChange = {
                    knownOnly = it
                    sharely.receiveKnownDevicesOnly = it
                })
                Text("  Accept only from my devices and contacts")
            }
            Text("This is the default for the Nearby receive control. You can change it there for an individual session.", style = MaterialTheme.typography.bodySmall)
        }
        InfoCard {
            Text("Transfer notifications", style = MaterialTheme.typography.titleSmall)
            Text(if (notificationsGranted) "Allowed. Sharely can show foreground transfer notifications." else "Off. Android may hide transfer notifications while receiving.")
            if (Build.VERSION.SDK_INT >= 33 && !notificationsGranted) {
                TextButton(onClick = { notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS) }) {
                    Text("Allow notifications")
                }
            } else {
                TextButton(onClick = {
                    context.startActivity(
                        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                            .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName),
                    )
                }) { Text("Open notification settings") }
            }
        }
        InfoCard {
            Text("Server", style = MaterialTheme.typography.titleSmall)
            Text(sharely.serverUrl ?: "Not configured")
            Text("Change the server address from Account settings.", style = MaterialTheme.typography.bodySmall)
        }
        Text("Sharely keeps received files private until you save a copy.")
    }
}
