import SwiftUI

struct ContentView: View {
    @AppStorage(AppSettings.welcomedKey) private var welcomed = false
    @Environment(\.scenePhase) private var phase
    @State private var requests = DirectRequests.waiting
    @ObservedObject private var nav = Navigator.shared
    @ObservedObject private var chats = Chats.shared
    @ObservedObject private var asking = Asking.shared
    @ObservedObject private var rooms = Rooms.shared

    var body: some View {
        if let message = Sharely.shared.openError {
            NavigationStack {
                StartupProblemView(message: message)
                    .navigationTitle("Startup problem")
            }
        } else {
            TabView(selection: $nav.tab) {
                NavigationStack(path: $nav.home) { HomeView().places() }
                    .tabItem { Label("Home", systemImage: "house") }
                    .tag(Tab.home)
                NavigationStack { ChatsView().navigationTitle("Chats") }
                    .tabItem { Label("Chats", systemImage: "bubble.left.and.bubble.right") }
                    .badge(chats.unread)
                    .tag(Tab.chats)
                NavigationStack(path: $nav.people) { PeopleView().navigationTitle("People").places() }
                    .tabItem { Label("People", systemImage: "person.2") }
                    .badge(chats.asks)
                    .tag(Tab.people)
                NavigationStack(path: $nav.me) { MeView().navigationTitle("Me").places() }
                    .tabItem { Label("Me", systemImage: "person.crop.circle") }
                    .tag(Tab.me)
            }
            .overlay(alignment: .top) { banner }
            .fullScreenCover(isPresented: Binding(get: { !welcomed }, set: { welcomed = !$0 })) {
                WelcomeView { welcomed = true }
            }
            .fullScreenCover(item: $nav.over) { over in
                switch over {
                case .send: SendFlow()
                case .receive: ReceiveView()
                }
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
                requests = DirectRequests.waiting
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
            .task(id: phase) {
                if phase == .active { await Myself.shared.look() }
            }
            // Another device may ask to send while the app is open, push or no push.
            .task(id: phase) {
                while phase == .active && !Task.isCancelled {
                    _ = try? await Task.detached { try DirectRequests.check(announce: false) }.value
                    requests = DirectRequests.waiting
                    try? await Task.sleep(nanoseconds: 10_000_000_000)
                }
            }
        }
    }

    /// Go where a notice leads: to its chat, or to requests and invitations.
    private func follow(_ chat: String?) {
        chats.notice = nil
        if let chat {
            nav.openChat(chat)
        } else {
            nav.over = nil
            nav.tab = .people
        }
    }

    /// A sender who waits, or something new in another chat for some seconds.
    @ViewBuilder
    private var banner: some View {
        if let request = requests.first {
            HStack(spacing: 12) {
                Text("\(request.name) wants to send you a file").font(.subheadline.bold())
                Spacer(minLength: 0)
                Button("Open") { nav.over = .receive }.buttonStyle(PillStyle(strong: true))
            }
            .modifier(OnTop())
        } else if asking.file != nil, nav.over != .receive {
            AskAboutFile().padding(.horizontal, 12)
        } else if RoomQuestions.any(rooms.state), nav.over != .receive, nav.home.last != .connection || nav.tab != .home {
            VStack { RoomQuestions() }.padding(.horizontal, 12)
        } else if let word = rooms.word {
            Text(word.text)
                .font(.subheadline)
                .foregroundStyle(word.isError ? Color.red : Color.primary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .modifier(OnTop())
                .task(id: word.text) {
                    try? await Task.sleep(nanoseconds: 5_000_000_000)
                    if !Task.isCancelled { rooms.word = nil }
                }
        } else if let notice = chats.notice {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(notice.title).font(.subheadline.bold())
                    Text(notice.text).font(.subheadline).lineLimit(2)
                }
                Spacer(minLength: 0)
                Button("Open") { follow(notice.chat) }
                Button { chats.notice = nil } label: { Image(systemName: "xmark").accessibilityLabel("Dismiss") }
            }
            .modifier(OnTop())
            .task(id: "\(notice.title) \(notice.text)") {
                try? await Task.sleep(nanoseconds: 8_000_000_000)
                if !Task.isCancelled { chats.notice = nil }
            }
        }
    }

    private func lookForSharedFiles() {
        SharedFolder.tidy()
        guard SharedFiles.shared.refresh() else { return }
        Selection.shared.files = SharedFiles.shared.files.map { PickedFile($0) }
        nav.send(at: .to)
    }
}

/// The card a notice stands on, over the screens.
private struct OnTop: ViewModifier {
    func body(content: Content) -> some View {
        content
            .padding(14)
            .background(Color.card, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
            .shadow(color: .black.opacity(0.15), radius: 14, y: 4)
            .padding(.horizontal, 12)
    }
}
