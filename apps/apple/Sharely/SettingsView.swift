import SwiftUI

struct SettingsView: View {
    @AppStorage(AppSettings.knownDevicesOnlyKey) private var knownDevicesOnly = true
    @AppStorage(AppSettings.crashReportingKey) private var crashReporting = false

    var body: some View {
        Form {
            Section {
                Toggle("Accept only from my devices and contacts", isOn: $knownDevicesOnly)
            } header: {
                Text("Nearby receiving")
            } footer: {
                Text("Where the switch on the Nearby tab starts. You can change it there for a single receive.")
            }
            Section {
                Text(Sharely.shared.serverUrl ?? "Not set")
            } header: {
                Text("Server")
            } footer: {
                Text("Change the address on the Account tab.")
            }
            Section {
                Toggle("Send crash reports to Sharely", isOn: Binding(
                    get: { crashReporting },
                    set: { on in
                        crashReporting = on
                        CrashReports.shared.switched()
                    }
                ))
            } header: {
                Text("Crash reporting")
            } footer: {
                Text("Off by default. If you turn it on and Sharely crashes, the next launch sends the kind of crash, the positions in the program's code, the app version, the day, and your account and device IDs to Sharely's own server, when you have an account. No third-party crash service is used. Reports are kept for 30 days and deleted with your account. File contents, keys, message text and contacts are never included.")
            }
            Section {
                Text("Version \(version)")
            } footer: {
                Text("Received files stay private to Sharely until you save or share a copy.")
            }
        }
    }

    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "unknown"
    }
}
