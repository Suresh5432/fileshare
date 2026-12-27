package dev.sharely.android

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel

/** Notes that sync across the account's other devices and merge concurrent edits. */
@Composable
fun NotesScreen(sharely: Sharely, onBack: () -> Unit) {
    var view by remember { mutableIntStateOf(0) }
    Column(Modifier.fillMaxSize()) {
        TopLine("Notes and clipboard", onBack)
        Column(Modifier.padding(horizontal = 16.dp)) { Segments(listOf("Notes", "Clipboard"), view) { view = it } }
        if (view == 0) Notes(sharely) else ClipboardScreen(sharely)
    }
}

@Composable
private fun Notes(sharely: Sharely) {
    val notesViewModel: NotesViewModel = viewModel(
        factory = NotesViewModel.factory(sharely),
    )
    val state = notesViewModel.state

    LaunchedEffect(notesViewModel) { notesViewModel.syncWhileVisible() }

    ScreenColumn {
        val current = state.openNote
        if (current == null) {
            SectionTitle("Notes")
            Row {
                OutlinedTextField(
                    value = state.newTitle,
                    onValueChange = notesViewModel::setNewTitle,
                    label = { Text("New note title") },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
                TextButton(
                    enabled = !state.busy && state.newTitle.isNotBlank(),
                    onClick = notesViewModel::createNote,
                ) { Text("Create") }
            }
            if (state.notes.isEmpty()) Text("No notes yet.", style = MaterialTheme.typography.bodySmall)
            state.notes.forEach { note ->
                OutlinedButton(
                    onClick = { notesViewModel.openNote(note) },
                    enabled = !state.busy,
                    modifier = Modifier.fillMaxWidth(),
                ) { Text(note.title.ifBlank { "Untitled" }) }
            }
        } else {
            SectionTitle(current.title.ifBlank { "Untitled" })
            OutlinedTextField(
                value = state.text,
                onValueChange = notesViewModel::setText,
                modifier = Modifier.fillMaxWidth().heightIn(min = 240.dp),
            )
            Row {
                TextButton(enabled = !state.busy && state.dirty, onClick = notesViewModel::saveNote) {
                    Text("Save")
                }
                TextButton(enabled = !state.busy, onClick = notesViewModel::closeNote) {
                    Text(if (state.dirty) "Discard changes" else "Close")
                }
                TextButton(enabled = !state.busy, onClick = { notesViewModel.requestDelete(current) }) {
                    Text("Delete")
                }
            }
        }
        state.message?.let { message ->
            Text(
                message,
                color = if (state.isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }

    state.noteToDelete?.let { note ->
        ConfirmDialog(
            title = "Delete “${note.title}”?",
            text = "It will be deleted on all your devices.",
            confirm = "Delete",
            onConfirm = { notesViewModel.deleteNote(note) },
            onDismiss = notesViewModel::cancelDelete,
        )
    }
}
