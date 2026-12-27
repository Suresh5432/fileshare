package dev.sharely.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import uniffi.sharely_ffi.DocumentKind
import uniffi.sharely_ffi.DocumentSummary

data class NotesUiState(
    val notes: List<DocumentSummary> = emptyList(),
    val newTitle: String = "",
    val openNote: DocumentSummary? = null,
    val text: String = "",
    /** The text the editor last got from the client; saving sends it along. */
    val base: String = "",
    val dirty: Boolean = false,
    val noteToDelete: DocumentSummary? = null,
    val busy: Boolean = false,
    val message: String? = null,
    val isError: Boolean = false,
)

/** Owns note document operations and their server synchronization. */
class NotesRepository(private val sharely: Sharely) {
    fun serverConfigured(): Boolean = sharely.serverUrl != null

    suspend fun listNotes(): List<DocumentSummary> = io {
        sharely.client.listDocuments().filter { it.kind == DocumentKind.NOTE }
    }

    suspend fun noteText(docId: ByteArray): String = io { sharely.client.noteText(docId) }

    suspend fun createNote(title: String) {
        io {
            sharely.client.createNote(title)
            syncNow()
        }
    }

    /** Returns the note's text now, with edits from other devices since [base] merged in. */
    suspend fun saveNote(docId: ByteArray, base: String, text: String): String =
        io { sharely.client.saveNoteText(docId, base, text) }

    suspend fun send() { io { syncNow() } }

    suspend fun deleteNote(docId: ByteArray) {
        io {
            sharely.client.deleteDocument(docId)
            syncNow()
        }
    }

    suspend fun sync(waitSeconds: ULong) = io { sharely.client.syncDocuments(waitSeconds) }

    private fun syncNow() {
        if (sharely.serverUrl != null) sharely.client.syncDocuments(0uL)
    }
}

class NotesViewModel(private val repository: NotesRepository) : ViewModel() {
    var state by mutableStateOf(NotesUiState())
        private set

    suspend fun syncWhileVisible() {
        reload()
        while (currentCoroutineContext().isActive && repository.serverConfigured()) {
            try {
                val report = repository.sync(20uL)
                if (report.changedDocIds.isNotEmpty()) {
                    reload()
                    val before = state
                    val current = before.openNote
                    if (current != null && !before.dirty && report.changedDocIds.any { it.contentEquals(current.docId) }) {
                        val text = repository.noteText(current.docId)
                        // Unless the user typed, saved or closed the note meanwhile.
                        if (state.openNote === current && !state.dirty && state.base == before.base) {
                            state = state.copy(text = text, base = text)
                        }
                    }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                show(error.userMessage(), error = true)
                delay(10_000)
            }
        }
    }

    fun setNewTitle(title: String) { state = state.copy(newTitle = title) }
    fun setText(text: String) { state = state.copy(text = text, dirty = true) }
    fun cancelDelete() { state = state.copy(noteToDelete = null) }
    fun requestDelete(note: DocumentSummary) { state = state.copy(noteToDelete = note) }

    fun openNote(note: DocumentSummary) = perform("Opening…") {
        val text = repository.noteText(note.docId)
        state = state.copy(openNote = note, text = text, base = text, dirty = false, noteToDelete = null)
        null
    }

    fun createNote() = perform("Creating…") {
        val title = state.newTitle.trim()
        repository.createNote(title)
        reload()
        state = state.copy(newTitle = "")
        null
    }

    fun saveNote() {
        val note = state.openNote ?: return
        val (base, text) = state.base to state.text
        perform("Saving…") {
            val now = repository.saveNote(note.docId, base, text)
            state = when {
                state.openNote !== note -> state
                state.text == text -> state.copy(text = now, base = now, dirty = false)
                // The user typed on: what they have now is based on what was just saved.
                else -> state.copy(base = text)
            }
            // Only now: if this fails, the note is saved all the same.
            repository.send()
            "Saved."
        }
    }

    fun closeNote() { state = state.copy(openNote = null, dirty = false) }

    fun deleteNote(note: DocumentSummary) = perform("Deleting…") {
        repository.deleteNote(note.docId)
        state = state.copy(openNote = null, dirty = false, noteToDelete = null)
        reload()
        "Deleted."
    }

    private suspend fun reload() {
        val notes = repository.listNotes()
        state = state.copy(notes = notes)
    }

    private fun perform(progress: String, action: suspend () -> String?) {
        if (state.busy) return
        state = state.copy(busy = true, message = progress, isError = false)
        viewModelScope.launch {
            try {
                val message = action()
                state = state.copy(busy = false, message = message, isError = false)
            } catch (error: Exception) {
                state = state.copy(busy = false, message = error.userMessage(), isError = true)
            }
        }
    }

    private fun show(message: String, error: Boolean) {
        state = state.copy(message = message, isError = error)
    }

    companion object {
        fun factory(sharely: Sharely): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(NotesViewModel::class.java))
                    return NotesViewModel(NotesRepository(sharely)) as T
                }
            }
    }
}
