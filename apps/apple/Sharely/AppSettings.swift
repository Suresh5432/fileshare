import Foundation

/// What the user chose in Settings, kept in user defaults. Views bind to the keys
/// with `@AppStorage`; the defaults here and there must agree.
enum AppSettings {
    static let knownDevicesOnlyKey = "sharely.known-devices-only"
    static let crashReportingKey = "sharely.crash-reporting"
    static let welcomedKey = "sharely.welcomed"

    /// Where the Nearby screen's own switch starts.
    static var knownDevicesOnly: Bool { flag(knownDevicesOnlyKey, default: true) }
    static var crashReporting: Bool { flag(crashReportingKey, default: false) }

    static func flag(_ key: String, default value: Bool) -> Bool {
        UserDefaults.standard.object(forKey: key) as? Bool ?? value
    }
}
