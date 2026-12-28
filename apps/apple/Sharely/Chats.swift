import AudioToolbox
import Foundation
import SwiftUI

/// Follows the chats while the app is on the screen: what is new, notices of it, and files
/// that save themselves. In the background `BackgroundWork` looks now and then.
@MainActor
final class Chats: ObservableObject {
    static let shared = Chats()

    /// Every chat, friend and group; nil until known, or without an account.
    @Published private(set) var list: ChatList?
    /// Counts looks at the server, since an edit leaves `list` as it was.
    @Published private(set) var changes = 0
    /// Something new to show in the app, until it is answered.
    @Published var notice: Notice?
    /// The chat on the screen: what comes in it is no news.
    @Published var open: String? {
        didSet {
            guard let open else { return }
            last = open
            if notice?.chat == open { notice = nil }
            Notices.remove(id: Self.noticeId(chat: open))
        }
    }
    /// The notice on the lock screen that was tapped: its chat, or "people".
    @Published var tapped: String?
    /// The chat that was open last, still seen while its screen slides away.
    private(set) var last = ""
    /// Files on their way, so none is saved twice at once.
    private var arriving: Set<Data> = []

    nonisolated static func noticeId(chat: String) -> String { "chat-\(chat)" }

    /// Unread messages, for the tab.
    var unread: Int {
        (list?.chats ?? []).filter { !$0.muted }.reduce(0) { $0 + Int($1.unread) }
    }

    /// Requests and invitations that wait for an answer.
    var asks: Int {
        guard let people = list?.people else { return 0 }
        return people.people.filter { $0.state == .asks }.count + people.groups.filter { !$0.accepted }.count
    }

    /// Runs until its task is cancelled.
    func follow() async {
        var after: Int64 = 0
        var mark = ""
        var saidHere = Date.distantPast
        while !Task.isCancelled {
            guard await hasAccount() else {
                list = nil
                (after, mark) = (0, "")
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                continue
            }
            if Date().timeIntervalSince(saidHere) > 25 {
                saidHere = Date()
                _ = try? await Sharely.shared.call { try $0.sayHere(here: true) }
            }
            do {
                // The server answers within 20 seconds, news or not. Requests are not news
                // to it, so they are looked for each time.
                let (from, seen) = (after, mark)
                let news = try await Sharely.shared.wait { try $0.chatNews(after: from, mark: seen) }
                if Task.isCancelled { break }
                try await look()
                (after, mark) = (news.newest, news.mark)
            } catch {
                try? await Task.sleep(nanoseconds: 10_000_000_000)
            }
        }
    }

    /// The user left the app.
    func leave() {
        Task { _ = try? await Sharely.shared.call { try $0.sayHere(here: false) } }
    }

    private func hasAccount() async -> Bool {
        guard Sharely.shared.serverUrl != nil else { return false }
        return (try? await Sharely.shared.call { try $0.ownAccount() != nil }) ?? false
    }

    /// Ask the server what is new. Also after the user did something.
    func look() async throws {
        guard await hasAccount() else {
            list = nil
            return
        }
        let looked = try await Sharely.shared.call { try $0.lookForNotices() }
        list = looked.chats
        changes += 1
        if let news = looked.notices.last(where: { $0.chat == nil || $0.chat != open }) {
            notice = news
            // The usual sound of a message that came.
            if news.chat != nil && AppSettings.chatSound { AudioServicesPlaySystemSound(1007) }
        }
        // Files go on arriving while the screens are used.
        Task { await saveFiles() }
    }

    private func saveFiles() async {
        guard let shares = try? await Sharely.shared.call({ try $0.chatFilesToSave() }) else { return }
        for share in shares {
            // The chat still offers what could not be saved.
            try? await receive(share) { client, folder in
                try client.receiveFromMailbox(shareId: share, outputDirectory: folder, watch: nil)
            }
        }
    }

    /// Save a file of a chat in the app and in Files; from there it can go to Photos.
    func receive(_ share: Data, _ get: @escaping (SharelyClient, String) throws -> ShareSummary) async throws {
        guard arriving.insert(share).inserted else { return }
        defer { arriving.remove(share) }
        let folder = Sharely.directory("received").path
        _ = try await Sharely.shared.call { Sharely.showInFiles(try get($0, folder).path) }
        changes += 1
    }

    /// For the background: tell of what is new on the lock screen. Blocks. Returns the files
    /// to save without asking.
    nonisolated static func lookInBackground() throws -> Set<Data> {
        let looked = try Sharely.shared.callNow { try $0.lookForNotices() }
        for news in looked.notices {
            Notices.show(
                id: news.chat.map(noticeId) ?? "people-\(news.text)", title: news.title, text: news.text,
                about: news.chat ?? "people"
            )
        }
        return Set(try Sharely.shared.callNow { try $0.chatFilesToSave() })
    }
}

/// What did not go. Text stays in its field instead.
@MainActor
final class Unsent: ObservableObject {
    static let shared = Unsent()

    struct One: Identifiable {
        let id = UUID()
        let chat: String
        let what: String
        let why: String
        let work: (SharelyClient) throws -> Void
    }

    @Published var list: [One] = []

    /// Send `what` to a chat. If it does not go, it waits there to be tried again.
    func send(_ what: String, to chat: String, _ state: ActionState, _ work: @escaping (SharelyClient) throws -> Void) {
        state.perform("Sending \(what)…") {
            do {
                try await Sharely.shared.call(work)
            } catch {
                self.list.append(One(chat: chat, what: what, why: describe(error), work: work))
                return nil
            }
            try await Chats.shared.look()
            return nil
        }
    }

    func again(_ one: One, _ state: ActionState) {
        guard !state.busy else { return }
        forget(one)
        send(one.what, to: one.chat, state, one.work)
    }

    func forget(_ one: One) { list.removeAll { $0.id == one.id } }
}

extension ActionState {
    /// Do something, then show what it changed.
    func change(_ working: String, said: String? = nil, _ work: @escaping (SharelyClient) throws -> Void) {
        perform(working) {
            try await Sharely.shared.call(work)
            try await Chats.shared.look()
            return said
        }
    }
}
