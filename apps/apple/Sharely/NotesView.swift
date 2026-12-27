import SwiftUI

/// Notes that sync across the account's devices and merge concurrent edits.
struct NotesView: View {
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @State private var notes: [DocumentSummary] = []
    @State private var newTitle = ""
    @State private var open: DocumentSummary?
    @State private var text = ""
    /// The text the editor last got from the client; saving sends it along.
    @State private var base = ""
    @State private var dirty = false
    @State private var deleting: DocumentSummary?

    var body: some View {
        GlassForm {
            if let note = open {
                Section(note.title.isEmpty ? "Untitled" : note.title) {
                    TextEditor(text: Binding(get: { text }, set: { text = $0; dirty = true }))
                        .frame(minHeight: 240)
                    Button("Save") { save(note) }.disabled(state.busy || !dirty)
                    Button(dirty ? "Discard changes" : "Close") {
                        open = nil
                        dirty = false
                    }
                    Button("Delete", role: .destructive) { deleting = note }.disabled(state.busy)
                }
            } else {
                Section("Notes") {
                    HStack {
                        TextField("New note title", text: $newTitle)
                        Button("Create") { create() }.disabled(state.busy || newTitle.isEmpty)
                    }
                    if notes.isEmpty { Text("No notes yet.").font(.footnote) }
                    ForEach(notes, id: \.docId) { note in
                        Button(note.title.isEmpty ? "Untitled" : note.title) { openNote(note) }
                            .disabled(state.busy)
                    }
                }
            }
            Section { StatusLine(state: state) }
        }
        .task {
            try? await reload()
            // Post local edits and pick up other devices' while the screen is open.
            while !Task.isCancelled, sharely.serverUrl != nil {
                do {
                    let report = try await sharely.call { try $0.syncDocuments(waitSeconds: 20) }
                    if !report.changedDocIds.isEmpty {
                        try await reload()
                        if let current = open, !dirty, report.changedDocIds.contains(current.docId) {
                            let before = base
                            let fresh = try await sharely.call { try $0.noteText(docId: current.docId) }
                            // Unless the user typed, saved or closed the note meanwhile.
                            if open?.docId == current.docId, !dirty, base == before {
                                text = fresh
                                base = fresh
                            }
                        }
                    }
                } catch {
                    state.show(describe(error), error: true)
                    try? await Task.sleep(nanoseconds: 10_000_000_000)
                }
            }
        }
        .confirmationDialog(
            "Delete “\(deleting?.title ?? "note")”?",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            titleVisibility: .visible
        ) {
            Button("Delete", role: .destructive) {
                guard let note = deleting else { return }
                let hasServer = sharely.serverUrl != nil
                state.perform("Deleting…") {
                    try await sharely.call { client in
                        try client.deleteDocument(docId: note.docId)
                        if hasServer { _ = try client.syncDocuments(waitSeconds: 0) }
                    }
                    open = nil
                    try await reload()
                    return "Deleted."
                }
            }
        } message: {
            Text("It will be deleted on all your devices.")
        }
    }

    private func reload() async throws {
        notes = try await sharely.call { try $0.listDocuments() }.filter { $0.kind == .note }
    }

    private func create() {
        let title = newTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        state.perform("Creating…") {
            _ = try await sharely.call { try $0.createNote(title: title) }
            newTitle = ""
            try await reload()
            return nil
        }
    }

    private func openNote(_ note: DocumentSummary) {
        state.perform("Opening…") {
            text = try await sharely.call { try $0.noteText(docId: note.docId) }
            base = text
            dirty = false
            open = note
            return nil
        }
    }

    private func save(_ note: DocumentSummary) {
        let (started, current) = (base, text)
        let hasServer = sharely.serverUrl != nil
        state.perform("Saving…") {
            let now = try await sharely.call {
                try $0.saveNoteText(docId: note.docId, base: started, text: current)
            }
            if open?.docId == note.docId {
                if text == current {
                    text = now
                    base = now
                    dirty = false
                } else {
                    // The user typed on: what they have now is based on what was just saved.
                    base = current
                }
            }
            // Only now: if this fails, the note is saved all the same.
            if hasServer { _ = try await sharely.call { try $0.syncDocuments(waitSeconds: 0) } }
            return "Saved."
        }
    }
}
