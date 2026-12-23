import SwiftUI

/// The files other apps shared with Sharely that are not sent yet.
@MainActor
final class SharedFiles: ObservableObject {
    static let shared = SharedFiles()
    @Published private(set) var files: [URL] = []

    /// Look for new ones. True if there are any that were not there before.
    @discardableResult
    func refresh() -> Bool {
        let found = SharedFolder.files()
        let new = found.contains { !files.contains($0) }
        if found != files { files = found }
        return new
    }

    /// Call after sending `file`, wherever it came from.
    func sent(_ file: URL) {
        SharedFolder.remove(file)
        refresh()
    }
}

/// Offers those files on a screen that sends. Shows nothing if there are none.
struct SharedFilesSection: View {
    @Binding var picked: URL?
    @ObservedObject private var shared = SharedFiles.shared

    var body: some View {
        if !shared.files.isEmpty {
            Section {
                ForEach(shared.files, id: \.self) { file in
                    Button { picked = file } label: {
                        Label(file.lastPathComponent, systemImage: picked == file ? "checkmark.circle.fill" : "doc")
                    }
                    .swipeActions(edge: .trailing) {
                        Button("Remove", role: .destructive) {
                            if picked == file { picked = nil }
                            shared.sent(file)
                        }
                    }
                }
            } header: {
                Text("Shared from other apps")
            } footer: {
                Text("Tap one to send it from here. Files you do not send are removed after a week.")
            }
        }
    }
}
