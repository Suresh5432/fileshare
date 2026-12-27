package dev.sharely.android

import android.content.Intent
import android.provider.Settings
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import uniffi.sharely_ffi.PersonState

/** The user, and everything that is not sending, chats or people. */
@Composable
fun MeScreen(onOpen: (Screen) -> Unit) {
    val context = LocalContext.current
    val profile by Myself.profile.collectAsState()
    val chats by Chats.list.collectAsState()
    LaunchedEffect(Unit) { Myself.refresh(context) }
    Column(Modifier.fillMaxSize()) {
        TopLine("Me") {
            IconAction(Icons.Bell, "Notification settings", {
                context.startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName))
            })
        }
        Page {
            Column(Modifier.fillMaxWidth().card(), horizontalAlignment = Alignment.CenterHorizontally) {
                val mine = profile
                if (mine == null) {
                    Column(Modifier.padding(20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        Face(null, "?", 84.dp)
                        Hint("Sign in to chat with friends and send to them anywhere.")
                        WideButton("Sign in or create an account") { onOpen(Screen.ACCOUNT) }
                    }
                } else {
                    Column(Modifier.padding(top = 20.dp, bottom = 14.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        Face(mine.avatar, mine.username ?: "Me", 84.dp)
                        Text(mine.username ?: "No username yet", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, modifier = Modifier.padding(top = 8.dp))
                        mine.email?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                    }
                    Figures(
                        "Sent" to files(mine.sent.files),
                        "Received" to files(mine.received.files),
                        "Friends" to (chats?.people?.people?.count { it.state == PersonState.FRIEND } ?: 0).toString(),
                    )
                }
            }
            RowsCard(
                listOf<@Composable () -> Unit>(
                    { LinkRow("Sent and received files", Icons.Receive, Tint.green, Tint.greenInk) { onOpen(Screen.HISTORY) } },
                    { LinkRow("My folders", Icons.Folder, Tint.violet, Tint.violetInk) { onOpen(Screen.FOLDERS) } },
                    { LinkRow("Notes and clipboard", Icons.Note, Tint.red, Tint.redInk) { onOpen(Screen.NOTES) } },
                    { LinkRow("My links", Icons.Link, Tint.blue, Tint.blueInk) { onOpen(Screen.LINKS) } },
                    { LinkRow("My devices", Icons.Phone, Tint.amber, Tint.amberInk) { onOpen(Screen.DEVICES) } },
                    { LinkRow("Account and settings", Icons.Settings, Tint.grey, Tint.greyInk) { onOpen(Screen.ACCOUNT) } },
                ),
            ) { it() }
        }
    }
}

private fun files(count: ULong) = "$count ${if (count == 1uL) "file" else "files"}"
