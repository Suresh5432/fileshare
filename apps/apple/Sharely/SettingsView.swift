import SwiftUI
import UIKit

struct SettingsView: View {
    @AppStorage(AppSettings.knownDevicesOnlyKey) private var knownDevicesOnly = true
    @AppStorage(AppSettings.backgroundDocumentSyncKey) private var backgroundDocumentSync = false
    @AppStorage(AppSettings.receiveByItselfKey) private var receiveByItself = false
    @AppStorage(AppSettings.pushKey) private var push = true
    @State private var notificationsAllowed: Bool?
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var phase
    @AppStorage(AppSettings.crashReportingKey) private var crashReporting = false

    var body: some View {
        GlassForm {
            Section {
                Toggle("Accept only from my devices and contacts", isOn: $knownDevicesOnly)
            } header: {
                Text("Nearby receiving")
            } footer: {
                Text("Where the switch on the Nearby tab starts. You can change it there for a single receive.")
            }
            Section {
                Toggle("Receive files by itself", isOn: $receiveByItself)
                Toggle("Sync notes and folders", isOn: $backgroundDocumentSync)
            } header: {
                Text("While Sharely is closed")
            } footer: {
                Text("Files your devices and contacts send through the inbox are then saved to Sharely without asking. iOS decides when Sharely may run, and a large file can take several turns. Nearby transfers and the clipboard need Sharely open.")
            }
            Section {
                Toggle("Wake Sharely when something arrives", isOn: $push)
                    .onChange(of: push) { _ in Task { await Push.switched() } }
                if notificationsAllowed == false {
                    Button("Allow notifications") { Task { await allowNotifications() } }
                }
            } header: {
                Text("Wake-ups")
            } footer: {
                Text("Uses Apple's push service. Apple handles a token for this app and learns when something is waiting and its random ID, never file names, senders or content. With this off, iOS still lets Sharely check now and then."
                    + (notificationsAllowed == false ? " Without notifications, files are waiting in the Inbox when you open Sharely." : ""))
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
        // Also after a visit to iOS's Settings.
        .task(id: phase) { notificationsAllowed = await Notices.allowed() }
    }

    /// iOS asks only the first time; after a no, its Settings are the only way.
    private func allowNotifications() async {
        notificationsAllowed = await Notices.ask()
        if notificationsAllowed == false, let settings = URL(string: UIApplication.openSettingsURLString) {
            openURL(settings)
        }
    }

    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "unknown"
    }
}
