import Foundation

/// Files other apps share with Sharely, on their way from the share extension to the
/// app. Both are separate programs; this folder of their app group is all they share.
/// Compiled into both.
enum SharedFolder {
    static let group = "group.dev.sharely.ios"

    /// Nil if this build is not signed for the app group.
    static var url: URL? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)?
            .appendingPathComponent("shared", isDirectory: true)
    }

    /// Copy `file` in under `name`, in a folder of its own. It appears only once it is
    /// complete, so the app never picks up half a file.
    static func add(_ file: URL, name: String) throws {
        guard let url else { throw CocoaError(.fileWriteNoPermission) }
        let manager = FileManager.default
        let id = UUID().uuidString
        let partial = url.appendingPathComponent(".\(id)", isDirectory: true)
        try manager.createDirectory(at: partial, withIntermediateDirectories: true)
        do {
            try manager.copyItem(at: file, to: partial.appendingPathComponent(clean(name)))
            try manager.moveItem(at: partial, to: url.appendingPathComponent(id, isDirectory: true))
        } catch {
            try? manager.removeItem(at: partial)
            throw error
        }
    }

    /// The files waiting, oldest first.
    static func files() -> [URL] {
        guard let url else { return [] }
        return entries(of: url).compactMap { folder in
            folder.lastPathComponent.hasPrefix(".") ? nil : entries(of: folder).first
        }
    }

    /// Whether `file` came from here, so it may be removed once it is sent.
    static func holds(_ file: URL) -> Bool {
        guard let url else { return false }
        return file.standardizedFileURL.path.hasPrefix(url.standardizedFileURL.path + "/")
    }

    static func remove(_ file: URL) {
        guard holds(file) else { return }
        try? FileManager.default.removeItem(at: file.deletingLastPathComponent())
    }

    /// Drop files nobody sent for a week, and copies that were cut short.
    static func tidy(now: Date = Date()) {
        guard let url else { return }
        for folder in entries(of: url) where now.timeIntervalSince(created(folder)) > 7 * 24 * 3600 {
            try? FileManager.default.removeItem(at: folder)
        }
    }

    private static func entries(of folder: URL) -> [URL] {
        let all = try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.creationDateKey])
        return (all ?? []).sorted { created($0) < created($1) }
    }

    private static func created(_ url: URL) -> Date {
        (try? url.resourceValues(forKeys: [.creationDateKey]))?.creationDate ?? .distantPast
    }

    private static func clean(_ name: String) -> String {
        let cleaned = name.components(separatedBy: CharacterSet(charactersIn: "/\\:").union(.controlCharacters))
            .joined(separator: "_").trimmingCharacters(in: CharacterSet(charactersIn: ". "))
        return cleaned.isEmpty ? "shared-file" : String(cleaned.suffix(120))
    }
}
