import SwiftUI

/// The user, and everything that is not sending, chats or people.
struct MeView: View {
    @ObservedObject private var myself = Myself.shared
    @ObservedObject private var chats = Chats.shared
    @Environment(\.openURL) private var openURL

    var body: some View {
        Page {
            Card {
                if let mine = myself.profile {
                    VStack(spacing: 4) {
                        Face(avatar: mine.avatar, name: mine.username ?? "Me", size: 84)
                        Text(mine.username ?? "No username yet").font(.title2.bold()).padding(.top, 4)
                        if let email = mine.email { Text(email).font(.footnote).foregroundStyle(.secondary) }
                    }
                    .padding(.vertical, 18)
                    Figures(figures: [
                        ("Sent", files(mine.sent.files)), ("Received", files(mine.received.files)),
                        ("Friends", "\((chats.list?.people.people ?? []).filter { $0.state == .friend }.count)"),
                    ])
                } else {
                    VStack(spacing: 12) {
                        Face(avatar: nil, name: "?", size: 84)
                        Hint("Sign in to chat with friends and send to them anywhere.")
                        NavigationLink("Sign in or create an account", value: Place.account).buttonStyle(BigButtonStyle())
                    }
                    .padding(18)
                }
            }
            Card {
                row("Sent and received files", "tray.and.arrow.down", 0xDFF5E8, 0x0B6B38, .history)
                line
                row("My folders", "folder", 0xECE9FF, 0x5B48DB, .folders)
                line
                row("Notes and clipboard", "square.and.pencil", 0xFDE6E4, 0xB8322A, .notes)
                line
                row("My links", "link", 0xE4E9FF, 0x3347DD, .links)
                line
                row("My devices", "laptopcomputer.and.iphone", 0xFFF0D6, 0x8F5600, .devices)
                line
                row("Account and settings", "gearshape", 0xE8EBF5, 0x3F4873, .account)
            }
            .buttonStyle(.plain)
        }
        .toolbar {
            ToolbarItem(placement: .navigationBarTrailing) {
                Button {
                    if let settings = URL(string: UIApplication.openSettingsURLString) { openURL(settings) }
                } label: { Image(systemName: "bell") }
                    .accessibilityLabel("Notification settings")
            }
        }
        .onAppear { Task { await myself.look() } }
    }

    private var line: some View { Divider().padding(.horizontal, 14) }

    private func files(_ count: UInt64) -> String { "\(count) \(count == 1 ? "file" : "files")" }

    private func row(_ title: String, _ symbol: String, _ back: UInt32, _ ink: UInt32, _ place: Place) -> some View {
        NavigationLink(value: place) {
            CardRow(title: title) { Badge(symbol: symbol, back: Color(hex: back), ink: Color(hex: ink)) } end: { Forward() }
        }
    }
}
