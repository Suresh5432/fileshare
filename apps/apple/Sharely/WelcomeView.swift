import SwiftUI

/// Shown once, on the first launch.
struct WelcomeView: View {
    let done: () -> Void

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                Text("Welcome to Sharely").font(.largeTitle.bold())
                Text("Move files straight between nearby devices, or send them through your account's inbox when a device is not around.")
                point("wifi", "Nearby", "Choose a file, find a device on the same network, and send. To receive, keep Sharely open. iOS asks once whether Sharely may use your local network: nearby transfers need it.")
                point("tray", "Inbox", "Send to your other devices, a contact or a group when they are not nearby. Received files stay private to Sharely until you save a copy.")
                point("chart.pie", "Free plan", "Sending through the server has limits: files up to 2 GB, 5 GB waiting in inboxes, 10 recipients at a time, and 3 active links. Nearby transfers have none.")
                point("bell", "Know when a file is waiting", "Sharely can tell you while it is closed. Allow notifications under Settings, and choose there what it may do in the background.")
                point("checkmark.shield", "Check who receives your files", "Send to your devices or a contact when you can. After a nearby transfer with an unknown device, compare the fingerprint on both screens.")
            }
            .padding(24)
        }
        .background(Ribbon())
        .safeAreaInset(edge: .bottom) {
            Button(action: done) { Text("Get started").frame(maxWidth: .infinity) }
                .buttonStyle(GlassButtonStyle())
                .padding(24)
                .background(.bar)
        }
        .interactiveDismissDisabled()
    }

    private func point(_ symbol: String, _ title: String, _ text: String) -> some View {
        HStack(alignment: .top, spacing: 16) {
            Image(systemName: symbol).font(.title2).foregroundStyle(Color.sharely).frame(width: 32)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.headline)
                Text(text).foregroundStyle(.secondary)
            }
        }
        .padding(18)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
    }
}
