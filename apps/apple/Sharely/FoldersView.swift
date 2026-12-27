import SwiftUI

/// Folders of files kept on all of the account's devices. The list syncs as a
/// document; each file's contents travel through the mailbox and are fetched
/// when opened.
struct FoldersView: View {
    private let sharely = Sharely.shared
    private let bodies = Sharely.directory("folder-files")
    @StateObject private var state = ActionState()
    @State private var folders: [DocumentSummary] = []
    @State private var newTitle = ""
    @State private var open: DocumentSummary?
    @State private var files: [FolderFile] = []
    @State private var subfolder = ""
    @State private var picking = false
    /// A fetched file, copied under its own name so the share sheet shows it.
    @State private var ready: URL?
    @State private var removing: FolderFile?
    @State private var deleting: DocumentSummary?

    var body: some View {
        GlassForm {
            if let folder = open {
                Section {
                    TextField("Put new files in (optional), e.g. 2026/trip", text: $subfolder)
                        .textInputAutocapitalization(.never)
                    Button("Add file") { picking = true }.disabled(state.busy)
                } header: {
                    Text(folder.title.isEmpty ? "Untitled" : folder.title)
                }
                Section {
                    if files.isEmpty { Text("This folder is empty.").font(.footnote) }
                    ForEach(files, id: \.path) { file in
                        let here = FileManager.default.fileExists(atPath: bodies.appendingPathComponent(file.contentHash.hex).path)
                        VStack(alignment: .leading, spacing: 4) {
                            Text(file.path).bold()
                            Text(formatBytes(file.size) + (here ? " · on this device" : "")).font(.footnote)
                            HStack {
                                Button(here ? "Open" : "Download") { fetch(file, in: folder) }
                                if here { Button("Resend") { resend(file, in: folder) } }
                                Button("Remove", role: .destructive) { removing = file }
                            }
                            .buttonStyle(.borderless)
                            .disabled(state.busy)
                        }
                    }
                    if let ready {
                        ShareLink(item: ready) { Label("Save or share \(ready.lastPathComponent)", systemImage: "square.and.arrow.up") }
                    }
                } footer: {
                    Text("Files are kept encrypted on the server for all your devices, including ones you add later, and fetched when you open them. If your storage is full, new files reach only your current devices; tap Resend once there is space.")
                }
                Section {
                    Button("Back to folders") {
                        open = nil
                        files = []
                        ready = nil
                    }
                    Button("Delete folder", role: .destructive) { deleting = folder }.disabled(state.busy)
                }
            } else {
                Section("Folders") {
                    HStack {
                        TextField("New folder name", text: $newTitle)
                        Button("Create") { create() }
                            .disabled(state.busy || newTitle.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                    if folders.isEmpty { Text("No folders yet.").font(.footnote) }
                    ForEach(folders, id: \.docId) { folder in
                        Button(folder.title.isEmpty ? "Untitled" : folder.title) {
                            open = folder
                            subfolder = ""
                            ready = nil
                            state.perform("Opening…") {
                                try await reload()
                                return nil
                            }
                        }
                        .disabled(state.busy)
                    }
                }
            }
            Section { StatusLine(state: state) }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result, let folder = open { add(url, to: folder) }
        }
        .task {
            try? await reload()
            while !Task.isCancelled, sharely.serverUrl != nil {
                do {
                    let report = try await sharely.call { try $0.syncDocuments(waitSeconds: 20) }
                    if !report.changedDocIds.isEmpty { try await reload() }
                } catch {
                    state.show(describe(error), error: true)
                    try? await Task.sleep(nanoseconds: 10_000_000_000)
                }
            }
        }
        .confirmationDialog(
            "Remove \(removing?.path ?? "file")?",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            titleVisibility: .visible
        ) {
            Button("Remove", role: .destructive) {
                if let file = removing, let folder = open { remove(file, from: folder) }
            }
        } message: {
            Text("It will be removed from this folder on all your devices.")
        }
        .confirmationDialog(
            "Delete “\(deleting?.title ?? "folder")”?",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            titleVisibility: .visible
        ) {
            Button("Delete", role: .destructive) {
                if let folder = deleting { delete(folder) }
            }
        } message: {
            Text("The folder and its file list will be deleted on all your devices.")
        }
    }

    private var hasServer: Bool { sharely.serverUrl != nil }

    private func reload() async throws {
        let current = open
        let (loadedFolders, loadedFiles) = try await sharely.call { client -> ([DocumentSummary], [FolderFile]) in
            let folders = try client.listDocuments().filter { $0.kind == .folder }
            let files = try current.map { try client.folderFiles(docId: $0.docId) } ?? []
            return (folders, files.sorted { $0.path < $1.path })
        }
        folders = loadedFolders
        files = loadedFiles
    }

    private func create() {
        let title = newTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        let hasServer = self.hasServer
        state.perform("Creating…") {
            try await sharely.call { client in
                _ = try client.createFolder(title: title)
                if hasServer { _ = try client.syncDocuments(waitSeconds: 0) }
            }
            newTitle = ""
            try await reload()
            return nil
        }
    }

    private func add(_ url: URL, to folder: DocumentSummary) {
        let prefix = subfolder.trimmingCharacters(in: CharacterSet(charactersIn: "/ "))
        let hasServer = self.hasServer
        let bodies = self.bodies.path
        state.perform("Encrypting and uploading…") {
            let file = try await sharely.call { client -> FolderFile in
                let source = try Sharely.copyPicked(url)
                defer { try? FileManager.default.removeItem(at: source.deletingLastPathComponent()) }
                // Pick up other devices' edits first, so this one does not undo them.
                if hasServer { _ = try client.syncDocuments(waitSeconds: 0) }
                let name = source.lastPathComponent
                let added = try client.addFolderFile(
                    docId: folder.docId,
                    sourcePath: source.path,
                    path: prefix.isEmpty ? name : "\(prefix)/\(name)",
                    bodyDirectory: bodies,
                    chunkSize: chunkSize
                )
                if hasServer { _ = try client.syncDocuments(waitSeconds: 0) }
                return added
            }
            try await reload()
            if file.keptOnServer { return "Added \(file.path)." }
            return file.shareId == nil
                ? "Added \(file.path), but your storage is full: free some space, then tap Resend."
                : "Added \(file.path). Your storage is full, so only your current devices get it."
        }
    }

    private func fetch(_ file: FolderFile, in folder: DocumentSummary) {
        let bodies = self.bodies.path
        state.perform("Fetching…") {
            let copy = try await sharely.call { client -> URL in
                let body = URL(fileURLWithPath: try client.fetchFolderFile(docId: folder.docId, path: file.path, bodyDirectory: bodies))
                let name = file.path.split(separator: "/").last.map(String.init) ?? "file"
                let directory = FileManager.default.temporaryDirectory.appendingPathComponent("folder-open", isDirectory: true)
                try? FileManager.default.removeItem(at: directory)
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                let target = directory.appendingPathComponent(name)
                try FileManager.default.copyItem(at: body, to: target)
                return target
            }
            ready = copy
            try await reload()
            return "Ready. Use Save or share to keep or open it."
        }
    }

    private func resend(_ file: FolderFile, in folder: DocumentSummary) {
        let hasServer = self.hasServer
        let bodies = self.bodies.path
        state.perform("Uploading…") {
            try await sharely.call { client in
                if hasServer { _ = try client.syncDocuments(waitSeconds: 0) }
                _ = try client.resendFolderFile(docId: folder.docId, path: file.path, bodyDirectory: bodies, chunkSize: chunkSize)
                if hasServer { _ = try client.syncDocuments(waitSeconds: 0) }
            }
            try await reload()
            return "Uploaded again for your devices."
        }
    }

    private func remove(_ file: FolderFile, from folder: DocumentSummary) {
        let hasServer = self.hasServer
        state.perform("Removing…") {
            try await sharely.call { client in
                if hasServer { _ = try client.syncDocuments(waitSeconds: 0) }
                _ = try client.removeFolderFiles(docId: folder.docId, paths: [file.path])
                if hasServer { _ = try client.syncDocuments(waitSeconds: 0) }
            }
            try await reload()
            return "Removed."
        }
    }

    private func delete(_ folder: DocumentSummary) {
        let hasServer = self.hasServer
        state.perform("Deleting…") {
            try await sharely.call { client in
                try client.deleteDocument(docId: folder.docId)
                if hasServer { _ = try client.syncDocuments(waitSeconds: 0) }
            }
            open = nil
            files = []
            try await reload()
            return "Deleted."
        }
    }
}
