package dev.sharely.android

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.foundation.text.KeyboardOptions
import uniffi.sharely_ffi.OpenedLink
import uniffi.sharely_ffi.ShareLinkInfo
import java.io.File

/** Links anyone can open in a browser; the key is only in the link. */
@Composable
fun LinksScreen(sharely: Sharely) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var picked by remember { mutableStateOf<Uri?>(null) }
    var expiresDays by remember { mutableStateOf("") }
    var maxDownloads by remember { mutableStateOf("") }
    var created by remember { mutableStateOf<String?>(null) }
    var links by remember { mutableStateOf<List<ShareLinkInfo>>(emptyList()) }
    var deleting by remember { mutableStateOf<ShareLinkInfo?>(null) }
    var openUrl by remember { mutableStateOf("") }
    var opened by remember { mutableStateOf<OpenedLink?>(null) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        picked = uri
        if (uri != null) state.show("Chosen: ${context.displayName(uri)}")
    }
    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        val file = opened ?: return@rememberLauncherForActivityResult
        if (uri != null) {
            scope.perform(state, "Saving…") {
                io {
                    context.copyToUri(File(file.path), uri)
                    File(file.path).delete()
                }
                opened = null
                "Saved."
            }
        }
    }

    fun refresh() {
        scope.perform(state, "Loading links…") {
            links = io { sharely.client.listShareLinks() }
            null
        }
    }

    LaunchedEffect(Unit) { if (sharely.serverUrl != null) refresh() }

    ScreenColumn {
        SectionTitle("New link")
        WideButton("Choose file", enabled = !state.busy) { picker.launch(arrayOf("*/*")) }
        Row {
            OutlinedTextField(
                value = expiresDays,
                onValueChange = { expiresDays = it.filter(Char::isDigit) },
                label = { Text("Days to keep") },
                placeholder = { Text("plan maximum") },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                singleLine = true,
                modifier = Modifier.weight(1f),
            )
            OutlinedTextField(
                value = maxDownloads,
                onValueChange = { maxDownloads = it.filter(Char::isDigit) },
                label = { Text("Max downloads") },
                placeholder = { Text("unlimited") },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                singleLine = true,
                modifier = Modifier.weight(1f),
            )
        }
        WideButton("Create link", enabled = !state.busy && picked != null, state = state) {
            val uri = picked ?: return@WideButton
            scope.perform(state, "Encrypting and uploading…") {
                val link = io {
                    val source = context.copyToCache(uri)
                    try {
                        sharely.client.createShareLink(
                            source.absolutePath,
                            CHUNK_SIZE,
                            expiresDays.toUIntOrNull(),
                            maxDownloads.toUIntOrNull(),
                            File(context.cacheDir, "link-work").absolutePath,
                        )
                    } finally {
                        source.parentFile?.deleteRecursively()
                    }
                }
                created = link.url
                picked = null
                links = io { sharely.client.listShareLinks() }
                "Link ready. Anyone with it can download the file until it expires."
            }
        }
        created?.let { url ->
            InfoCard {
                Text("Share this link now: it cannot be shown again.", style = MaterialTheme.typography.titleSmall)
                Text(url, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
                Row {
                    TextButton(onClick = { context.copyText("Sharely link", url) }) { Text("Copy") }
                    TextButton(onClick = { context.shareText(url) }) { Text("Share") }
                    TextButton(onClick = { created = null }) { Text("Done") }
                }
            }
        }

        SectionTitle("Your links")
        WideButton("Refresh", enabled = !state.busy) { refresh() }
        if (links.isEmpty()) Text("No live links.", style = MaterialTheme.typography.bodySmall)
        links.forEach { link ->
            key(link.linkId.toHex()) {
                SwipeToDelete(enabled = !state.busy, onDelete = { deleting = link }) {
                    InfoCard {
                        Text(formatBytes(link.sizeBytes), style = MaterialTheme.typography.titleSmall)
                        Text(
                            "Downloads: ${link.downloadCount}/${link.maxDownloads?.toString() ?: "unlimited"} · until ${link.expiresAt.take(10)}",
                            style = MaterialTheme.typography.bodySmall,
                        )
                        TextButton(enabled = !state.busy, onClick = { deleting = link }) { Text("Delete") }
                    }
                }
            }
        }

        SectionTitle("Open a link")
        OutlinedTextField(
            value = openUrl,
            onValueChange = { openUrl = it },
            label = { Text("Sharely link") },
            modifier = Modifier.fillMaxWidth(),
        )
        WideButton("Download", enabled = !state.busy && openUrl.isNotBlank(), state = state) {
            scope.perform(state, "Downloading and decrypting…") {
                val link = io {
                    sharely.client.openShareLink(openUrl.trim(), File(context.cacheDir, "opened").absolutePath)
                }
                opened = link
                openUrl = ""
                "Downloaded ${link.fileName} (${formatBytes(link.sizeBytes)})."
            }
        }
        opened?.let { link ->
            WideButton("Save ${link.fileName}…", enabled = !state.busy) { saver.launch(File(link.path).name) }
        }
        StatusLine(state)
    }

    deleting?.let { link ->
        ConfirmDialog(
            title = "Delete this link?",
            text = "Anyone who has it will no longer be able to download the file.",
            confirm = "Delete",
            onConfirm = {
                scope.perform(state, "Deleting…") {
                    io { sharely.client.deleteShareLink(link.linkId) }
                    links = links.filterNot { it.linkId.contentEquals(link.linkId) }
                    "Link deleted."
                }
            },
            onDismiss = { deleting = null },
        )
    }
}
