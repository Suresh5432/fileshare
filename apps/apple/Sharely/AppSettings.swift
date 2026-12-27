import Foundation

/// What the user chose in Settings, kept in user defaults. Views bind to the keys
/// with `@AppStorage`; the defaults here and there must agree.
enum AppSettings {
    static let knownDevicesOnlyKey = "sharely.known-devices-only"
    static let crashReportingKey = "sharely.crash-reporting"
    static let backgroundDocumentSyncKey = "sharely.background-document-sync"
    static let receiveByItselfKey = "sharely.receive-by-itself"
    static let pushKey = "sharely.push"
    /// Light, dark, or as the phone is when it is empty.
    static let lookKey = "sharely.look"
    /// The chats kept at the top, one key per line.
    static let favouriteChatsKey = "sharely.favourite-chats"
    static let welcomedKey = "sharely.welcomed"

    /// Where the Nearby screen's own switch starts.
    static var knownDevicesOnly: Bool { flag(knownDevicesOnlyKey, default: true) }
    static var crashReporting: Bool { flag(crashReportingKey, default: false) }

    static var backgroundDocumentSync: Bool { flag(backgroundDocumentSyncKey, default: false) }
    static var receiveByItself: Bool { flag(receiveByItselfKey, default: false) }
    static var push: Bool { flag(pushKey, default: true) }

    static func flag(_ key: String, default value: Bool) -> Bool {
        UserDefaults.standard.object(forKey: key) as? Bool ?? value
    }
}
