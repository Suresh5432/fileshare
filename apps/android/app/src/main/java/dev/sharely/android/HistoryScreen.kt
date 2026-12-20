package dev.sharely.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import java.io.File
import java.text.DateFormat
import java.util.Date

@Composable
fun HistoryScreen() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var files by remember { mutableStateOf<List<File>>(emptyList()) }
    var selected by remember { mutableStateOf<File?>(null) }

    fun refresh() {
        val directory = File(context.filesDir, "received")
        files = directory.listFiles()
            ?.filter(File::isFile)
            ?.sortedByDescending(File::lastModified)
            .orEmpty()
    }

    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(mimeTypeForFileName(selected?.name))) { uri ->
        val file = selected ?: return@rememberLauncherForActivityResult
        if (uri != null) {
            scope.perform(state, "Saving ${file.name}…") {
                io { context.copyToUri(file, uri) }
                "Saved ${file.name}."
            }
        }
    }

    LaunchedEffect(Unit) { refresh() }
    ScreenColumn {
        SectionTitle("Received files")
        Text("Files received by Sharely stay private to this app until you save a copy.")
        OutlinedButton(onClick = ::refresh, enabled = !state.busy, modifier = Modifier.fillMaxWidth()) {
            Text("Refresh history")
        }
        if (files.isEmpty()) Text("No received files yet.")
        files.forEach { file ->
            InfoCard {
                Text(file.name, style = androidx.compose.material3.MaterialTheme.typography.titleSmall)
                Text("${formatBytes(file.length().toULong())} · ${DateFormat.getDateTimeInstance().format(Date(file.lastModified()))}")
                Row {
                    TextButton(enabled = !state.busy, onClick = {
                        selected = file
                        saver.launch(file.name)
                    }) { Text("Save a copy…") }
                }
            }
        }
        StatusLine(state)
    }
}
