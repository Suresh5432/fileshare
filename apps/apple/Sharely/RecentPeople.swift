import SwiftUI

/// Someone files went to or came from. `chat` is where to write to them, for a friend or a group.
struct RecentPerson: Identifiable {
    let name: String
    let at: Date
    let chat: ChatInfo?
    var id: String { chat?.key ?? name }

    /// Whom the user shared with last, each once, newest first. All devices without a name
    /// count as one.
    static func among(_ history: [TransferRecord], _ chats: [ChatInfo], _ contacts: [ContactInfo]) -> [RecentPerson] {
        var seen = Set<String>()
        var people: [RecentPerson] = []
        for transfer in history where transfer.succeeded && transfer.route != .link {
            // The device says it for sure; a name only if one chat alone has it.
            let contact = contacts.first { one in
                one.devices.contains { !$0.deviceId.isEmpty && $0.deviceId == transfer.peerDeviceId }
            }
            let account = contact?.userId?.hex
            var chat = chats.first { $0.key == account }
            if chat == nil {
                let named = chats.filter { $0.name == transfer.peerName }
                if named.count == 1 { chat = named[0] }
            }
            if chat?.blocked == true { continue }
            let person = RecentPerson(
                name: chat?.name ?? transfer.peerName ?? "Unknown device",
                at: Date(timeIntervalSince1970: TimeInterval(transfer.atUnix)), chat: chat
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
                                Face(avatar: one.chat?.avatar, name: one.name, size: 56, online: one.chat?.online == true)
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
