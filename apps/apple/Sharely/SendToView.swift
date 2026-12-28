import SwiftUI

/// People nearby on a radar, then friends, groups and the user's own devices: one tap sends.
/// To `invite` is to send them the files that are on their way already.
struct SendToView: View {
    var invite = false
    private let sharely = Sharely.shared
    @ObservedObject private var nav = Navigator.shared
    @ObservedObject private var chats = Chats.shared
    @ObservedObject private var outgoing = Outgoing.shared
    @State private var peers: [PeerInfo] = []
    @State private var devices: [AccountDeviceInfo] = []
    @State private var contacts: [ContactInfo] = []
    @State private var groups: [RecipientGroupInfo] = []
    @ObservedObject private var rooms = Rooms.shared
    @State private var here = UUID()
    /// Who gets the files once the user confirms that they are the right ones.
    @State private var strangers: [Receiver] = []
    @State private var problem: String?
    /// Why nobody nearby can be found, while that lasts.
    @State private var unreachable: String?
    @State private var showsDirect = false

    private var verb: String { invite ? "Invite" : "Send" }
    private var friends: [ChatInfo] { (chats.list?.chats ?? []).filter { $0.canWrite && !$0.blocked } }

    /// On the same Wi-Fi the phones find each other by themselves, and are faster that way.
    private var near: [Receiver] {
        peers.map(nearby) + (rooms.state?.peers ?? []).filter { one in !peers.contains { $0.isSame(one) } }.map {
            .room(name: $0.name, avatar: $0.avatar, peer: $0.id, known: $0.kind != .stranger || $0.link == .connected)
        }
    }

    var body: some View {
        let near = self.near
        return Page {
            RoomQuestions()
            Card { Radar(peers: near.map { to in OnRadar(id: to.id, name: to.name, avatar: to.avatar) { ask([to]) } }, looking: true).padding(8) }
            Hint(near.isEmpty
                ? "Looking for people nearby. Ask them to open Sharely and tap Receive, or to open sharely.shop on a computer."
                : invite ? "Tap a picture to send them the same files." : "Tap a picture to send.")
            if !invite && near.count > 1 {
                Button("Send to all \(near.count)") { ask(near) }.buttonStyle(PillStyle(strong: true))
            }
            // Without a Wi-Fi of its own the server may still know who is near.
            if let problem = problem ?? (near.isEmpty ? unreachable : nil) { Hint(problem, isError: true) }
            if !invite && outgoing.running { Button("See what is being sent") { nav.steps = [.sending] }.buttonStyle(PillStyle()) }
            if rooms.state != nil { SeekCode() }
            friendsPart
            mine
            contactsPart
            other
        }
        .navigationTitle(invite ? "Invite people" : "Send to")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .navigationBarTrailing) { ScanButton() } }
        .onAppear { rooms.enter(here, receiving: false) }
        .onDisappear { rooms.leave(here) }
        .task { await load() }
        .task { await look() }
        .alert(
            strangers.count > 1 ? "Send to all \(strangers.count)?" : "Send to a device you do not know?",
            isPresented: Binding(get: { !strangers.isEmpty }, set: { if !$0 { strangers = [] } })
        ) {
            let all = strangers
            Button("Send") { send(all) }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(
                strangers.count > 1
                    ? "They are \(namesOf(strangers.map(\.name))). You do not know them all, and nothing proves the names they give."
                    : "It calls itself \(strangers.first?.name ?? ""), but Sharely cannot check whose device this is. Send only if you know it."
            )
        }
    }

    @ViewBuilder
    private var friendsPart: some View {
        if !friends.isEmpty {
            Heading("Friends and groups")
            Rows(friends) { chat in
                let others = chat.group.map { $0.members.filter { $0.accepted && !$0.isMe }.count }
                CardRow(title: chat.name, detail: about(chat, others)) {
                    Face(avatar: chat.avatar, name: chat.name, size: 44, online: chat.online)
                } end: {
                    Button(verb) { send(.chat(name: chat.name, avatar: chat.avatar, key: chat.key)) }
                        .buttonStyle(PillStyle())
                        .disabled(others == 0)
                }
            }
        } else if chats.list == nil {
            Card {
                Button { nav.open(.account) } label: {
                    CardRow(title: "Send to friends far away", detail: "Sign in to send to anyone, wherever they are") {
                        Badge(symbol: "person.2.fill", back: .button, round: true)
                    } end: { Forward() }
                }
                .buttonStyle(.plain)
            }
        }
    }

    private func about(_ chat: ChatInfo, _ others: Int?) -> String {
        if let others { return "Group · \(others) other \(others == 1 ? "person" : "people")" }
        return chat.online ? "Online" : "Gets it when they are back"
    }

    @ViewBuilder
    private var mine: some View {
        if !devices.isEmpty {
            Heading("My devices")
            Card {
                CardRow(title: "My other devices", detail: devices.map(\.name).joined(separator: ", ")) {
                    Badge(symbol: "laptopcomputer.and.iphone", back: Kind.files.color, size: 44, round: true)
                } end: { Button(verb) { send(.myDevices) }.buttonStyle(PillStyle()) }
            }
        }
    }

    @ViewBuilder
    private var contactsPart: some View {
        // A friend is among the contacts too.
        let names = Set(friends.map(\.name))
        let rest = contacts.filter { !names.contains($0.name) }
        if !rest.isEmpty || !groups.isEmpty {
            Heading("Contacts")
            Rows(rest.map { Receiver.contact($0) } + groups.map { Receiver.contacts($0) }) { to in
                CardRow(title: to.name) { Face(avatar: nil, name: to.name, size: 44) } end: {
                    Button(verb) { send(to) }.buttonStyle(PillStyle())
                }
            }
        }
    }

    @ViewBuilder
    private var other: some View {
        Heading("Other ways")
        Card {
            Button { makeLink() } label: {
                CardRow(title: "Someone else? Make a link", detail: "For one file at a time, no app needed") {
                    Badge(symbol: "link", back: Color(hex: 0xE4E9FF), ink: Color(hex: 0x3347DD))
                } end: { Forward() }
            }
            .buttonStyle(.plain)
            if !direct.isEmpty {
                Divider().padding(.horizontal, 14)
                Button { withAnimation { showsDirect.toggle() } } label: {
                    CardRow(title: "Straight to one device", detail: "Over the internet, not stored on the server") {
                        Badge(symbol: "iphone", back: Color(hex: 0xDFF5E8), ink: Color(hex: 0x0B6B38))
                    } end: { Forward() }
                }
                .buttonStyle(.plain)
                if showsDirect {
                    Hint("They have to accept each file within \(DirectRequests.senderWaits / 60) minutes; keep Sharely open meanwhile. If the two devices cannot connect directly, a public relay passes on the encrypted data. It sees both internet addresses, not the file.")
                    ForEach(Array(direct.enumerated()), id: \.offset) { _, to in
                        CardRow(title: to.name) { Face(avatar: nil, name: to.name, size: 38) } end: {
                            Button(verb) { send(to) }.buttonStyle(PillStyle())
                        }
                    }
                }
            }
        }
    }

    /// This account's other devices and the contacts' devices.
    private var direct: [Receiver] {
        devices.map { Receiver.direct(name: "My \($0.name)", device: $0.deviceId) } + contacts.flatMap { contact in
            contact.devices.filter { !$0.revoked }.map { Receiver.direct(name: "\(contact.name) (\($0.name))", device: $0.deviceId) }
        }
    }

    private func load() async {
        devices = (try? await sharely.call { try $0.ownAccount()?.devices.filter { !$0.isThisDevice } }) ?? []
        contacts = (try? await sharely.call { try $0.listContacts() }) ?? []
        groups = (try? await sharely.call { try $0.listRecipientGroups() }) ?? []
    }

    private func look() async {
        // A device that misses one look is not gone yet.
        var missed = 0
        while !Task.isCancelled {
            do {
                let found = try await sharely.wait { try $0.discoverPeers(timeoutMs: 900) }
                    // It may still be waiting for files itself.
                    .filter { $0.deviceId != Incoming.shared.device }
                missed = found.isEmpty ? missed + 1 : 0
                if !found.isEmpty || missed > 2 { peers = found }
                unreachable = nil
            } catch {
                unreachable = describe(error)
            }
            try? await Task.sleep(nanoseconds: 600_000_000)
        }
    }

    private func nearby(_ peer: PeerInfo) -> Receiver {
        let trust: Trust = peer.isOwnDevice ? .mine : peer.contactId.map { Trust.contact($0) } ?? .anyone
        return .nearby(
            name: peer.name ?? peer.saidName ?? "Unknown device", avatar: chats.picture(of: peer), device: peer.deviceId, address: peer.address, trust: trust
        )
    }

    private func ask(_ to: [Receiver]) {
        if to.contains(where: \.isStranger) { strangers = to } else { send(to) }
    }

    private func send(_ to: Receiver) { send([to]) }

    private func send(_ all: [Receiver]) {
        if invite {
            guard let to = all.first else { return }
            if outgoing.invite(to) { nav.steps = [.sending] } else { problem = "\(to.name) gets these files already." }
            return
        }
        if outgoing.start(Selection.shared.files, to: all) {
            Selection.shared.files = []
            nav.steps = [.sending]
        } else {
            problem = "Something is still being sent. Wait for it to finish, or stop it first."
        }
    }

    private func makeLink() {
        guard let file = invite ? outgoing.files.first?.file : Selection.shared.files.first else { return }
        if case .file(let url) = file.source {
            nav.linkFile = url
            nav.open(.links, in: .home)
            return
        }
        Task {
            do {
                nav.linkFile = try await file.copy()
                nav.open(.links, in: .home)
            } catch {
                problem = describe(error)
            }
        }
    }
}
