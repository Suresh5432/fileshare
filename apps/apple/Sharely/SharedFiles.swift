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
