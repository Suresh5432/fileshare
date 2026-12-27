import SwiftUI

struct ContentView: View {
    @AppStorage(AppSettings.welcomedKey) private var welcomed = false
    @Environment(\.scenePhase) private var phase
    @State private var selected = "Nearby"
    @State private var requests = DirectRequests.waiting.count
    @ObservedObject private var chats = Chats.shared

    var body: some View {
        if let message = Sharely.shared.openError {
            NavigationStack {
                StartupProblemView(message: message)
                    .navigationTitle("Startup problem")
            }
        } else {
            TabView(selection: $selected) {
                tab(NearbyView(), "Nearby", "wifi")
                tab(InboxView(), "Inbox", "tray").badge(requests)
                tab(ChatsView(), "Chats", "bubble.left.and.bubble.right").badge(chats.unread)
                tab(PeopleView(openChat: openChat), "People", "person.2").badge(chats.asks)
                tab(LinksView(), "Links", "link")
                tab(ClipboardView(), "Clipboard", "doc.on.clipboard")
                tab(NotesView(), "Notes", "note.text")
                tab(FoldersView(), "Folders", "folder")
                tab(HistoryView(), "History", "clock.arrow.circlepath")
                tab(SettingsView(), "Settings", "gearshape")
                tab(AccountView(), "Account", "person.crop.circle")
            }
            .overlay(alignment: .top) { banner }
            .fullScreenCover(isPresented: Binding(get: { !welcomed }, set: { welcomed = !$0 })) {
                WelcomeView { welcomed = true }
            }
            // Files shared from another app wait to be sent from here.
            .onChange(of: phase) { now in
                switch now {
                case .active:
                    // The screens take over; a file cut short goes on from there.
                    BackgroundWork.shared.stop()
                    lookForSharedFiles()
                case .background:
                    BackgroundWork.shared.schedule()
                    chats.leave()
                default:
                    break
                }
            }
            .onAppear { lookForSharedFiles() }
            .onReceive(NotificationCenter.default.publisher(for: .directRequestsChanged)) { _ in
                requests = DirectRequests.waiting.count
            }
            // The tap may have started the app, before this screen was there.
            .onReceive(chats.$tapped) { about in
                guard let about else { return }
                DispatchQueue.main.async {
                    chats.tapped = nil
                    follow(about == "people" ? nil : about)
                }
            }
            .task(id: phase) {
                if phase == .active { await chats.follow() }
            }
            // Another device may ask to send while the app is open, push or no push.
            .task(id: phase) {
                while phase == .active && !Task.isCancelled {
                    _ = try? await Task.detached { try DirectRequests.check(announce: false) }.value
                    requests = DirectRequests.waiting.count
                    try? await Task.sleep(nanoseconds: 10_000_000_000)
                }
            }
        }
    }

    private func openChat(_ key: String) {
        selected = "Chats"
        chats.open = key
    }

    /// Go where a notice leads: to its chat, or to requests and invitations.
    private func follow(_ chat: String?) {
        chats.notice = nil
        if let chat { openChat(chat) } else { selected = "People" }
    }

    /// Something new in another chat, for some seconds.
    @ViewBuilder
    private var banner: some View {
        if let notice = chats.notice {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(notice.title).font(.subheadline.bold())
                    Text(notice.text).font(.subheadline).lineLimit(2)
                }
                Spacer(minLength: 0)
                Button("Open") { follow(notice.chat) }
                Button { chats.notice = nil } label: { Image(systemName: "xmark").accessibilityLabel("Dismiss") }
            }
            .padding(14)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
            .padding(.horizontal, 12)
            .task(id: "\(notice.title) \(notice.text)") {
                try? await Task.sleep(nanoseconds: 8_000_000_000)
                if !Task.isCancelled { chats.notice = nil }
            }
        }
    }

    private func lookForSharedFiles() {
        SharedFolder.tidy()
        if SharedFiles.shared.refresh() { selected = "Inbox" }
    }

    private func tab<Content: View>(_ content: Content, _ title: String, _ symbol: String) -> some View {
        NavigationStack {
            content.navigationTitle(title)
        }
        .tabItem { Label(title, systemImage: symbol) }
        .tag(title)
    }
}
