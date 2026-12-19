package dev.sharely.android

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import uniffi.sharely_ffi.DocumentKind
import uniffi.sharely_ffi.DocumentSummary

/** Notes that sync across the account's devices and merge concurrent edits. */
@Composable
fun NotesScreen(sharely: Sharely) {
    val scope = rememberCoroutineScope()
    val state = rememberActionState()
    var notes by remember { mutableStateOf<List<DocumentSummary>>(emptyList()) }
    var newTitle by remember { mutableStateOf("") }
    var open by remember { mutableStateOf<DocumentSummary?>(null) }
    var text by remember { mutableStateOf("") }
    var dirty by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf<DocumentSummary?>(null) }

    suspend fun reload() {
        notes = io { sharely.client.listDocuments() }.filter { it.kind == DocumentKind.NOTE }
    }

    LaunchedEffect(Unit) {
        runCatching { reload() }
        // Post local edits and pick up other devices' while the screen is open.
        while (isActive && sharely.serverUrl != null) {
            try {
                val report = io { sharely.client.syncDocuments(20uL) }
                if (report.changedDocIds.isNotEmpty()) {
                    reload()
                    val current = open
                    if (current != null && !dirty && report.changedDocIds.any { it.contentEquals(current.docId) }) {
                        text = io { sharely.client.noteText(current.docId) }
                    }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                state.show(error.userMessage(), error = true)
                delay(10_000)
            }
        }
    }

    ScreenColumn {
        val current = open
        if (current == null) {
            SectionTitle("Notes")
            Row {
                OutlinedTextField(
                    value = newTitle,
                    onValueChange = { newTitle = it },
                    label = { Text("New note title") },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
                TextButton(enabled = !state.busy && newTitle.isNotBlank(), onClick = {
                    scope.perform(state, "Creating…") {
                        io { sharely.client.createNote(newTitle.trim()) }
                        newTitle = ""
                        reload()
                        null
                    }
                }) { Text("Create") }
            }
            if (notes.isEmpty()) Text("No notes yet.", style = MaterialTheme.typography.bodySmall)
            notes.forEach { note ->
                OutlinedButton(
                    onClick = {
                        scope.perform(state, "Opening…") {
                            text = io { sharely.client.noteText(note.docId) }
                            dirty = false
                            open = note
                            null
                        }
                    },
                    enabled = !state.busy,
                    modifier = Modifier.fillMaxWidth(),
                ) { Text(note.title.ifBlank { "Untitled" }) }
            }
        } else {
            SectionTitle(current.title.ifBlank { "Untitled" })
            OutlinedTextField(
                value = text,
                onValueChange = {
                    text = it
                    dirty = true
                },
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 240.dp),
            )
            Row {
                TextButton(enabled = !state.busy && dirty, onClick = {
                    scope.perform(state, "Saving…") {
                        io {
                            sharely.client.setNoteText(current.docId, text)
                            if (sharely.serverUrl != null) sharely.client.syncDocuments(0uL)
                        }
                        dirty = false
                        "Saved."
                    }
                }) { Text("Save") }
                TextButton(enabled = !state.busy, onClick = {
                    open = null
                    dirty = false
                }) { Text(if (dirty) "Discard changes" else "Close") }
                TextButton(enabled = !state.busy, onClick = { deleting = current }) { Text("Delete") }
            }
        }
        StatusLine(state)
    }

    deleting?.let { note ->
        ConfirmDialog(
            title = "Delete “${note.title}”?",
            text = "It will be deleted on all your devices.",
            confirm = "Delete",
            onConfirm = {
                scope.perform(state, "Deleting…") {
                    io {
                        sharely.client.deleteDocument(note.docId)
                        if (sharely.serverUrl != null) sharely.client.syncDocuments(0uL)
                    }
                    open = null
                    reload()
                    "Deleted."
                }
            },
            onDismiss = { deleting = null },
        )
    }
}
