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
import androidx.lifecycle.viewmodel.compose.viewModel

@Composable
fun SettingsScreen(sharely: Sharely) {
    val context = LocalContext.current
    val settingsViewModel: SettingsViewModel = viewModel(
        factory = SettingsViewModel.factory(context, sharely),
    )
    val state = settingsViewModel.state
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
        InfoCard {
            Text("Look", style = MaterialTheme.typography.titleSmall)
            Segments(Look.names, Look.of(context)) { Look.choose(context, it) }
        }
        InfoCard {
            Text("Nearby receiving", style = MaterialTheme.typography.titleSmall)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Switch(checked = state.knownDevicesOnly, onCheckedChange = {
                    settingsViewModel.setKnownDevicesOnly(it)
                })
                Text("  Accept only from my devices and contacts")
            }
            Text("When it is off, anyone on the same Wi-Fi can send to you while the Receive screen is open.", style = MaterialTheme.typography.bodySmall)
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
            Text(state.serverUrl ?: "Not configured")
            Text("You can change it under Account.", style = MaterialTheme.typography.bodySmall)
        }
        InfoCard {
            Text("Background notes and folders", style = MaterialTheme.typography.titleSmall)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Switch(checked = state.backgroundDocumentSync, onCheckedChange = settingsViewModel::setBackgroundDocumentSync)
                Text("  Sync when the app is closed")
            }
            Text(
                (if (state.pushEnabled == true) "Changes arrive soon after they are made, and Android also checks periodically. "
                else "Android checks for document changes periodically when a network is available. ") +
                    "Clipboard updates still require Sharely to be open.",
                style = MaterialTheme.typography.bodySmall,
            )
        }
        state.pushEnabled?.let { enabled ->
            InfoCard {
                Text("Wake-ups", style = MaterialTheme.typography.titleSmall)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Switch(checked = enabled, onCheckedChange = settingsViewModel::setPush)
                    Text("  Tell me when a file is waiting")
                }
                Text(
                    "Uses Google's Firebase Cloud Messaging. Google handles a token for this install and learns when " +
                        "something is waiting and its random id, never file names, senders or content. With this off, " +
                        "Sharely finds new files when you open it.",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
        InfoCard {
            Text("Crash reporting", style = MaterialTheme.typography.titleSmall)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Switch(checked = state.crashReportingEnabled, onCheckedChange = settingsViewModel::setCrashReporting)
                Text("  Send crash reports to Sharely")
            }
            Text(
                "Off by default. If you turn it on, a crash stores the exception type and code frames " +
                    "on this device until the next launch. Sharely then sends them, with the app version, " +
                    "when the crash occurred and your account and device IDs, to Sharely's own server " +
                    "when you have an account and a server configured. No third-party crash service is used. " +
                    "Sharely keeps reports for 30 days and deletes them with your account. " +
                    "File contents, keys, message text, contacts and chunks are never included.",
                style = MaterialTheme.typography.bodySmall,
            )
        }
        state.serverUrl?.let { server ->
            RowsCard(listOf("Help and support" to "support", "Privacy" to "privacy")) { (title, page) ->
                LinkRow(title, if (page == "support") Icons.Chat else Icons.Doc, Tint.blue, Tint.blueInk, "Opens in your browser") {
                    val address = android.net.Uri.parse("${server.trimEnd('/')}/$page")
                    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, address)) }
                }
            }
        }
        if (Build.VERSION.SDK_INT >= 29) Hint("Received files are saved in Downloads, in the folder Sharely.")
    }
}
