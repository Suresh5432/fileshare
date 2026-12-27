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

    /// The same, but the file stays for as long as iOS keeps temporary ones. Returns where,
    /// or nil if it was not one of these.
    func sentButKept(_ file: URL) -> URL? {
        guard files.contains(file) else { return nil }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let target = folder.appendingPathComponent(file.lastPathComponent)
        defer { sent(file) }
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try FileManager.default.moveItem(at: file, to: target)
            return target
        } catch {
            return nil
        }
    }
}
