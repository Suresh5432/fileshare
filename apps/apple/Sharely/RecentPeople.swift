import SwiftUI

/// Someone files went to or came from. `chat` is where to write to them, for a friend or a
/// group; `met` is what is known of a device that is no contact.
struct RecentPerson: Identifiable {
    let name: String
    let at: Date
    let chat: ChatInfo?
    var met: MetPerson?
    var id: String { chat?.key ?? met?.userId ?? name }
    var avatar: UInt16? { chat?.avatar ?? met?.avatar }

    /// Whom the user shared with last, each once, newest first. All devices without a name
    /// count as one.
    static func among(_ history: [TransferRecord], _ chats: [ChatInfo], _ contacts: [ContactInfo], _ met: [String: MetPerson]) -> [RecentPerson] {
        var seen = Set<String>()
        var people: [RecentPerson] = []
        for transfer in history where transfer.succeeded && transfer.route != .link {
            // The device says it for sure; a name only if one chat alone has it.
            let contact = contacts.first { one in
                one.devices.contains { !$0.deviceId.isEmpty && $0.deviceId == transfer.peerDeviceId }
            }
            let one = met[transfer.peerDeviceId.hex]
            let account = contact?.userId?.hex ?? one?.userId
            var chat = chats.first { $0.key == account }
            if chat == nil {
                let named = chats.filter { $0.name == transfer.peerName }
                if named.count == 1 { chat = named[0] }
            }
            if chat?.blocked == true { continue }
            let person = RecentPerson(
                name: chat?.name ?? one?.name ?? transfer.peerName ?? "Unknown",
                at: Date(timeIntervalSince1970: TimeInterval(transfer.atUnix)), chat: chat, met: chat == nil ? one : nil
            )
            if seen.insert(person.id).inserted { people.append(person) }
        }
        return Array(people.prefix(12))
    }
}

/// Their faces in a row that scrolls sideways.
struct RecentPeople: View {
    let people: [RecentPerson]
    let pick: (RecentPerson) -> Void

    var body: some View {
        Card {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 0) {
                    ForEach(people) { one in
                        Button { pick(one) } label: {
                            VStack(spacing: 4) {
                                Face(avatar: one.avatar, name: one.name, size: 56, online: one.chat?.online == true)
                                Text(one.name).font(.subheadline.weight(.semibold)).lineLimit(1)
                                Text(one.at.formatted(.relative(presentation: .named, unitsStyle: .abbreviated)))
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                            }
                            .frame(width: 88)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 14)
            }
        }
    }
}

/// What to do with someone from the row: send them files, write to them, or ask them to be a
/// friend, so that files can go over the internet too.
struct PersonSheet: View {
    let person: RecentPerson
    @ObservedObject private var chats = Chats.shared
    @StateObject private var state = ActionState()
    @Environment(\.dismiss) private var dismiss

    private var known: PersonInfo? {
        guard let account = person.met?.userId else { return nil }
        return chats.list?.people.people.first { $0.userId == account }
    }

    private var about: String {
        if let chat = person.chat {
            if chat.group != nil { return "Group" }
            return chat.online ? "Friend · Online" : "Friend"
        }
        if known?.state == .asked { return "You asked them to be your friend. They have not answered yet." }
        if known?.state == .asks { return "They ask to be your friend." }
        if person.met?.userId != nil { return "Not a friend yet" }
        if person.met != nil { return "This is what their device calls itself. It has no Sharely account, or was not signed in." }
        return "A device without a name"
    }

    var body: some View {
        VStack(spacing: 12) {
            Face(avatar: person.avatar, name: person.name, size: 76, online: person.chat?.online == true)
            Text(person.name).font(.title3.bold()).lineLimit(1)
            Hint(about)
            if let chat = person.chat {
                Button { send(.chat(name: chat.name, avatar: chat.avatar, key: chat.key)) } label: { Label("Send files", systemImage: "paperplane.fill") }
                    .buttonStyle(BigButtonStyle())
                    .disabled(!chat.canWrite)
                Button("Open chat") {
                    dismiss()
                    Navigator.shared.openChat(chat.key)
                }
                .buttonStyle(PillStyle())
                Hint("Goes over the internet, so it works wherever they are. On the same Wi-Fi you can also tap Send and pick them on the radar.")
            } else {
                if let account = person.met?.userId, known?.state != .asked {
                    let accepts = known?.state == .asks
                    Button(accepts ? "Accept as friend" : "Add friend") { ask(account, accepts: accepts) }
                        .buttonStyle(PillStyle(strong: true))
                        .disabled(state.busy)
                }
                if let said = state.message { Text(said).font(.footnote).foregroundStyle(state.isError ? Color.red : Color.secondary) }
                Button { send(nil) } label: { Label("Send files", systemImage: "paperplane.fill") }.buttonStyle(PillStyle())
                Hint(person.met?.userId != nil
                    ? "Until you are friends, files go between you on the same Wi-Fi. Friends can also send over the internet."
                    : "Files go between you on the same Wi-Fi: they tap Receive, you pick them on the radar.")
            }
        }
        .padding(20)
        .frame(maxWidth: .infinity)
    }

    private func send(_ to: Receiver?) {
        dismiss()
        Navigator.shared.select(.images, to: to)
    }

    private func ask(_ account: String, accepts: Bool) {
        let name = person.name
        guard chats.list != nil else {
            dismiss()
            Navigator.shared.open(.account)
            return
        }
        state.perform("Asking…") {
            let friends = try await Sharely.shared.call { client -> Bool in
                if accepts {
                    try client.acceptPerson(userId: account)
                    return true
                }
                return try client.askPerson(name: name) == .friend
            }
            try? await Chats.shared.look()
            return friends ? "You are friends now." : "Request sent. Once they accept, you can send to each other anywhere."
        }
    }
}
