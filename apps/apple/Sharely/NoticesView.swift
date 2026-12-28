import SwiftUI

/// The list behind the bell.
@MainActor
final class Bell: ObservableObject {
    static let shared = Bell()

    @Published private(set) var unseen = 0

    func look() async {
        guard let all = try? await Sharely.shared.call({ try $0.earlierNotices() }) else { return }
        unseen = all.filter { !$0.seen }.count
    }

    /// List that a file came.
    func fileCame(_ name: String, from: String) async {
        let notice = Notice(kind: .file, chat: nil, title: name, text: "From \(from)")
        _ = try? await Sharely.shared.call { try $0.note(notice: notice) }
        await look()
    }
}

struct BellButton: View {
    @ObservedObject private var bell = Bell.shared
    @ObservedObject private var chats = Chats.shared

    var body: some View {
        NavigationLink(value: Place.notices) {
            Image(systemName: bell.unseen > 0 ? "bell.badge" : "bell").font(.title3)
        }
        .accessibilityLabel(bell.unseen > 0 ? "Notifications, \(bell.unseen) new" : "Notifications")
        .task(id: chats.changes) { await bell.look() }
    }
}

/// What happened lately. A tap leads to where it was.
struct NoticesView: View {
    @ObservedObject private var nav = Navigator.shared
    @ObservedObject private var chats = Chats.shared
    @State private var notices: [EarlierNotice]?

    var body: some View {
        Page {
            if let notices, !notices.isEmpty {
                Heading(text: "Lately") { Button("Clear") { clear() } }
                Rows(notices) { one in
                    Button { open(one) } label: { row(one) }.buttonStyle(.plain)
                }
            } else {
                Card { Hint(notices == nil ? "…" : "Messages, files and friend requests are listed here.").padding(.vertical, 26) }
            }
        }
        .navigationTitle("Notifications")
        .toolbar {
            ToolbarItem(placement: .navigationBarTrailing) {
                NavigationLink(value: Place.settings) { Image(systemName: "gearshape") }
                    .accessibilityLabel("Notification settings")
            }
        }
        .task(id: chats.changes) { await load() }
    }

    private func row(_ one: EarlierNotice) -> some View {
        let ago = Date(timeIntervalSince1970: Double(one.at)).formatted(.relative(presentation: .named))
        return CardRow(title: one.title, detail: "\(one.text) · \(ago)") {
            switch one.kind {
            case .message: Badge(symbol: "bubble.left", back: Color(hex: 0xE4E9FF), ink: Color(hex: 0x3347DD))
            case .file: Badge(symbol: "tray.and.arrow.down", back: Color(hex: 0xDFF5E8), ink: Color(hex: 0x0B6B38))
            case .people: Badge(symbol: "person.2", back: Color(hex: 0xECE9FF), ink: Color(hex: 0x5B48DB))
            }
        } end: {
            if !one.seen { Circle().fill(Color.red).frame(width: 9, height: 9).accessibilityLabel("New") }
        }
    }

    private func load() async {
        // As they were before this visit, so that the new ones stand out.
        let now = try? await Sharely.shared.call { client -> [EarlierNotice] in
            let all = try client.earlierNotices()
            try client.seeNotices()
            return all
        }
        guard let now else { return }
        let fresh = (notices ?? []).filter { !$0.seen }
        notices = now.map { one in
            var one = one
            if fresh.contains(where: { $0.at == one.at && $0.text == one.text }) { one.seen = false }
            return one
        }
        await Bell.shared.look()
    }

    private func clear() {
        Task {
            guard (try? await Sharely.shared.call { try $0.clearNotices() }) != nil else { return }
            notices = []
            await Bell.shared.look()
        }
    }

    private func open(_ one: EarlierNotice) {
        if let chat = one.chat {
            nav.openChat(chat)
        } else if one.kind == .people {
            nav.tab = .people
        } else {
            nav.open(.history, in: nav.tab == .me ? .me : .home)
        }
    }
}

/// What may interrupt the user.
struct NoticeSwitches: View {
    @State private var choices: NoticeChoices?

    var body: some View {
        Section {
            Toggle("Messages", isOn: which(\.messages))
            Toggle("Files that come or wait for you", isOn: which(\.files))
            Toggle("Friend requests and groups", isOn: which(\.people))
        } header: {
            Text("Notify me of")
        } footer: {
            Text("What you switch off is still listed under the bell.")
        }
        .disabled(choices == nil)
        .task { choices = try? await Sharely.shared.call { try $0.noticeChoices() } }
    }

    private func which(_ kind: WritableKeyPath<NoticeChoices, Bool>) -> Binding<Bool> {
        Binding(
            get: { choices?[keyPath: kind] ?? true },
            set: { on in
                guard let before = choices else { return }
                var now = before
                now[keyPath: kind] = on
                choices = now
                let kept = now
                Task {
                    if (try? await Sharely.shared.call { try $0.setNoticeChoices(choices: kept) }) == nil { choices = before }
                }
            }
        )
    }
}
