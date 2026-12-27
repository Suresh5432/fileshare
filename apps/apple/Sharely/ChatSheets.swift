import ImageIO
import PhotosUI
import SwiftUI

/// A button with a sheet of its own. In a form, only a row on the screen can open one.
struct SheetButton<Sheet: View>: View {
    let title: String
    var role: ButtonRole?
    @ViewBuilder let sheet: () -> Sheet
    @State private var open = false

    var body: some View {
        Button(title, role: role) { open = true }.sheet(isPresented: $open, content: sheet)
    }
}

/// A button that asks first.
struct ConfirmButton: View {
    let title: String
    let question: String
    let text: String
    let yes: String
    let action: () -> Void
    @State private var asking = false

    var body: some View {
        Button(title, role: .destructive) { asking = true }
            .confirmationDialog(question, isPresented: $asking, titleVisibility: .visible) {
                Button(yes, role: .destructive, action: action)
            } message: { Text(text) }
    }
}

/// What opens over the chats: groups, settings, reactions and stickers.
enum ChatSheet: Identifiable, View {
    case newGroup
    case findGroup
    case settings
    case group(String)
    case reactions(key: String, message: ChatMessage, state: ActionState)
    /// A file, looked at once more before it goes.
    case file(URL, to: String, send: () -> Void)
    case stickers(emoji: (String) -> Void, sticker: (StickerPicture) -> Void)

    var id: String {
        switch self {
        case .newGroup: return "new"
        case .findGroup: return "find"
        case .settings: return "settings"
        case .group(let id): return "group-\(id)"
        case .reactions: return "reactions"
        case .file: return "file"
        case .stickers: return "stickers"
        }
    }

    var body: some View {
        NavigationStack {
            switch self {
            case .newGroup: NewGroupView()
            case .findGroup: FindGroupView()
            case .settings: ChatSettingsView()
            case .group(let id): GroupView(id: id)
            case .reactions(let key, let message, let state): ReactionsView(key: key, message: message, state: state)
            case .file(let url, let to, let send): FileCheckView(url: url, to: to, send: send)
            case .stickers(let emoji, let sticker): StickersView(emoji: emoji, sticker: sticker)
            }
        }
        .tint(Color.sharely)
    }
}

/// The button that closes a sheet.
private struct Closes: ViewModifier {
    let title: String
    @Environment(\.dismiss) private var dismiss

    func body(content: Content) -> some View {
        content
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
    }
}

private extension View {
    func closes(_ title: String) -> some View { modifier(Closes(title: title)) }
}

private struct GroupRules: View {
    @Binding var isPublic: Bool
    @Binding var adminOnly: Bool

    var body: some View {
        Toggle("Public: my friends can find and join it", isOn: $isPublic)
        Toggle("Only I can write in it", isOn: $adminOnly)
    }
}

/// Friends to tick.
private struct FriendPicker: View {
    let friends: [PersonInfo]
    @Binding var chosen: Set<String>

    var body: some View {
        ForEach(friends, id: \.userId) { friend in
            Toggle(isOn: Binding(
                get: { chosen.contains(friend.userId) },
                set: { on in
                    if on { chosen.insert(friend.userId) } else { chosen.remove(friend.userId) }
                }
            )) {
                HStack {
                    Face(avatar: friend.avatar, name: friend.name, size: 32)
                    Text(friend.name)
                }
            }
        }
    }
}

private struct NewGroupView: View {
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var chats = Chats.shared
    @StateObject private var state = ActionState()
    @State private var name = ""
    @State private var isPublic = false
    @State private var adminOnly = false
    @State private var chosen: Set<String> = []

    var body: some View {
        let friends = (chats.list?.people.people ?? []).filter { $0.state == .friend && !$0.blocked }
        CardForm {
            Section {
                TextField("Group name", text: $name)
                GroupRules(isPublic: $isPublic, adminOnly: $adminOnly)
            }
            Section("Invite") {
                if friends.isEmpty { Text("You can invite friends later.") }
                FriendPicker(friends: friends, chosen: $chosen)
            }
            Section {
                ActionButton("Create", state: state) { create() }
                    .disabled(state.busy || name.trimmingCharacters(in: .whitespaces).isEmpty)
                StatusLine(state: state)
            }
        }
        .closes("New group")
    }

    private func create() {
        let (name, members) = (name.trimmingCharacters(in: .whitespaces), Array(chosen))
        let (open, only) = (isPublic, adminOnly)
        state.perform("Creating…") {
            let id = try await Sharely.shared.call {
                try $0.createSharedGroup(name: name, members: members, public: open, adminOnly: only)
            }
            try await chats.look()
            dismiss()
            chats.open = "group:\(id)"
            return nil
        }
    }
}

/// Public groups of friends.
private struct FindGroupView: View {
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var chats = Chats.shared
    @StateObject private var state = ActionState()
    @State private var name = ""
    @State private var found: [PublicGroup]?

    var body: some View {
        CardForm {
            Section {
                TextField("Group name", text: $name).onSubmit { search() }
                Button("Search") { search() }.disabled(state.busy)
            } footer: {
                Text("Public groups of your friends.")
            }
            Section {
                if found?.isEmpty == true { Text("Your friends have no public groups with that name.") }
                ForEach(found ?? [], id: \.groupId) { group in
                    HStack {
                        Face(avatar: nil, name: group.name, size: 36)
                        VStack(alignment: .leading) {
                            Text(group.name)
                            Text("\(group.members) joined\(group.admin.map { " · by \($0)" } ?? "")").font(.footnote)
                        }
                        Spacer()
                        Button("Join") { join(group) }.buttonStyle(.borderless).disabled(state.busy)
                    }
                }
                StatusLine(state: state)
            }
        }
        .closes("Find a group")
        .task { search() }
    }

    private func search() {
        let name = name.trimmingCharacters(in: .whitespaces)
        state.perform("Searching…") {
            found = try await Sharely.shared.call { try $0.publicGroups(name: name) }
            return nil
        }
    }

    private func join(_ group: PublicGroup) {
        state.perform("Joining…") {
            try await Sharely.shared.call { try $0.joinGroup(groupId: group.groupId) }
            try await chats.look()
            dismiss()
            chats.open = "group:\(group.groupId)"
            return nil
        }
    }
}

private struct FileCheckView: View {
    let url: URL
    let to: String
    let send: () -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var picture: UIImage?

    var body: some View {
        let file = PickedFile(url)
        CardForm {
            Section {
                if let picture {
                    Image(uiImage: picture).resizable().scaledToFit().frame(maxWidth: .infinity, maxHeight: 280).accessibilityHidden(true)
                }
                HStack(spacing: 12) {
                    KindBadge(kind: file.kind)
                    VStack(alignment: .leading) {
                        Text(file.name).bold()
                        if let size = file.size { Text(formatBytes(size)).font(.footnote).foregroundStyle(.secondary) }
                    }
                }
            }
            Section {
                Button("Send") {
                    dismiss()
                    send()
                }
            }
        }
        .closes("Send to \(to)?")
        .presentationDetents([.medium, .large])
        .task { picture = await Self.small(url) }
    }

    /// Nil when it is no picture.
    private static func small(_ url: URL) async -> UIImage? {
        await Task.detached {
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            let options: [CFString: Any] = [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: 900,
            ]
            guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
                  let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
            return UIImage(cgImage: image)
        }.value
    }
}

private struct ChatSettingsView: View {
    @AppStorage(AppSettings.chatSizeKey) private var size = 1
    @AppStorage(AppSettings.chatLookKey) private var look = 0
    @AppStorage(AppSettings.chatSoundKey) private var sound = false
    @Environment(\.dismiss) private var dismiss
    @StateObject private var state = ActionState()
    @State private var settings: ChatSettings?
    @State private var seen = true
    @State private var online = true

    var body: some View {
        CardForm {
            Section {
                Picker("Text size", selection: $size) { choices(AppSettings.chatSizes) }
                Picker("Background", selection: $look) { choices(AppSettings.chatLooks) }
                Toggle("Sound for new messages while Sharely is open", isOn: $sound)
            } footer: {
                Text("Only on this phone.")
            }
            if let now = settings {
                Section {
                    Toggle("Save files automatically", isOn: Binding(get: { now.saveFiles }, set: { settings?.saveFiles = $0 }))
                } footer: {
                    Text("Files from friends and groups are saved in Sharely as they come. From the chat they can go to Files or Photos.")
                }
                Section {
                    Toggle("Show what was written in notifications", isOn: Binding(get: { now.showWords }, set: { settings?.showWords = $0 }))
                }
                Section {
                    Toggle("Show others when I have seen a message", isOn: $seen)
                    Toggle("Show friends when I am online", isOn: $online)
                } footer: {
                    Text("If you hide one of these two, you do not see it of others either.")
                }
                Section { ActionButton("Save", state: state) { save(now) }.disabled(state.busy) }
            }
            Section { StatusLine(state: state) }
        }
        .closes("Chat settings")
        .task {
            do {
                let known = try await Sharely.shared.call { (try $0.chatSettings(), try $0.chats()) }
                (seen, online) = (known.1.showsSeen, known.1.showsOnline)
                settings = known.0
            } catch {
                state.show(describe(error), error: true)
            }
        }
    }

    private func choices(_ names: [String]) -> some View {
        ForEach(Array(names.enumerated()), id: \.offset) { at, name in Text(name).tag(at) }
    }

    private func save(_ now: ChatSettings) {
        let (seen, online) = (seen, online)
        state.perform("Saving…") {
            try await Sharely.shared.call {
                try $0.setChatSettings(settings: now)
                try $0.setChatShown(seen: seen, online: online)
            }
            try await Chats.shared.look()
            dismiss()
            return nil
        }
    }
}

/// Who is in a group, and for its admin, who can join and write.
private struct GroupView: View {
    let id: String
    @ObservedObject private var chats = Chats.shared
    @StateObject private var state = ActionState()
    @State private var chosen: Set<String> = []

    private var group: SharedGroup? { chats.list?.people.groups.first { $0.groupId == id } }

    var body: some View {
        CardForm {
            if let group {
                if group.isAdmin {
                    Section {
                        GroupRules(
                            isPublic: Binding(get: { group.public }, set: { change($0, group.adminOnly) }),
                            adminOnly: Binding(get: { group.adminOnly }, set: { change(group.public, $0) })
                        )
                        .disabled(state.busy)
                    }
                }
                Section("Members") {
                    ForEach(group.members, id: \.userId) { member in
                        HStack {
                            Face(avatar: member.avatar, name: member.name, size: 36)
                            VStack(alignment: .leading) {
                                Text(member.isMe ? "You" : member.name)
                                Text(member.isAdmin ? "Admin" : member.accepted ? "Member" : "Invited").font(.footnote)
                            }
                            Spacer()
                            if group.isAdmin && !member.isMe {
                                Button("Remove", role: .destructive) {
                                    let id = id
                                    state.change("Removing…") { try $0.leaveGroup(groupId: id, userId: member.userId) }
                                }
                                .buttonStyle(.borderless)
                                .disabled(state.busy)
                            }
                        }
                    }
                }
                let others = (chats.list?.people.people ?? []).filter { person in
                    person.state == .friend && !group.members.contains { $0.userId == person.userId }
                }
                if group.isAdmin && !others.isEmpty {
                    Section("Invite friends") {
                        FriendPicker(friends: others, chosen: $chosen)
                        Button("Invite") {
                            let (id, users) = (id, Array(chosen))
                            chosen = []
                            state.change("Inviting…", said: "Invited.") { try $0.inviteToGroup(groupId: id, members: users) }
                        }
                        .disabled(state.busy || chosen.isEmpty)
                    }
                }
            }
            Section { StatusLine(state: state) }
        }
        .closes(group?.name ?? "Group")
    }

    private func change(_ isPublic: Bool, _ adminOnly: Bool) {
        let id = id
        state.change("Saving…") { try $0.changeSharedGroup(groupId: id, public: isPublic, adminOnly: adminOnly) }
    }
}

private struct ReactionsView: View {
    let key: String
    let message: ChatMessage
    let state: ActionState
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        CardForm {
            Section {
                LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: 6), spacing: 12) {
                    ForEach(chatReactions(), id: \.self) { emoji in
                        let mine = message.reactions.contains { $0.mine && $0.emoji == emoji }
                        Button {
                            let (key, id) = (key, message.messageId)
                            dismiss()
                            state.change("Reacting…") { try $0.reactToMessage(key: key, messageId: id, emoji: mine ? nil : emoji) }
                        } label: {
                            Text(emoji).font(.title).padding(4).background(mine ? Color.sharely.opacity(0.25) : .clear, in: Circle())
                        }
                        .buttonStyle(.borderless)
                        .accessibilityLabel(mine ? "Take back \(emoji)" : "React with \(emoji)")
                    }
                }
            }
            if !message.reactions.isEmpty {
                Section {
                    ForEach(Array(message.reactions.enumerated()), id: \.offset) { _, one in Text("\(one.emoji) \(one.name)") }
                }
            }
        }
        .closes("React")
        .presentationDetents([.medium])
    }
}

/// Sharely's stickers, the user's own, and emoji to write with.
private struct StickersView: View {
    let emoji: (String) -> Void
    let sticker: (StickerPicture) -> Void
    @StateObject private var state = ActionState()
    @State private var own: [StickerPicture] = []
    @State private var picked: PhotosPickerItem?
    @State private var words = ""

    var body: some View {
        CardForm {
            Section {
                grid {
                    ForEach(stickers(), id: \.id) { one in
                        button(StickerPicture(id: one.id, picture: nil, words: nil), one.words)
                    }
                }
            }
            Section("Your stickers") {
                grid {
                    ForEach(Array(own.enumerated()), id: \.offset) { _, one in
                        VStack {
                            button(one, one.words ?? "Your sticker")
                            Button("Remove", role: .destructive) { remove(one) }.font(.caption).buttonStyle(.borderless)
                        }
                    }
                }
                PhotosPicker("Make one from a picture", selection: $picked, matching: .images)
                if picked != nil {
                    TextField("Words on it (optional)", text: $words)
                    ActionButton("Make the sticker", state: state) { make() }.disabled(state.busy)
                }
                StatusLine(state: state)
            }
            ForEach(chatEmoji(), id: \.name) { group in
                Section(group.name) {
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: 8), spacing: 8) {
                        ForEach(group.emoji, id: \.self) { one in
                            Button { emoji(one) } label: { Text(one).font(.title2) }.buttonStyle(.borderless)
                        }
                    }
                }
            }
        }
        .closes("Stickers and emoji")
        .presentationDetents([.medium, .large])
        .task { own = (try? await Sharely.shared.call { try $0.ownStickers() }) ?? [] }
    }

    private func grid<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: 4), spacing: 10, content: content)
    }

    @ViewBuilder
    private func button(_ one: StickerPicture, _ label: String) -> some View {
        if let image = Pictures.sticker(one) {
            Button { sticker(one) } label: { Image(uiImage: image).resizable().scaledToFit().frame(height: 74) }
                .buttonStyle(.borderless)
                .accessibilityLabel(label)
        }
    }

    private func make() {
        guard let picked else { return }
        let words = String(words.trimmingCharacters(in: .whitespacesAndNewlines).prefix(24))
        state.perform("Making it…") {
            guard let data = try await picked.loadTransferable(type: Data.self) else {
                throw AppError("That picture cannot be opened.")
            }
            own = try await Sharely.shared.call { client in
                _ = try client.addOwnSticker(
                    picture: try Pictures.drawSticker(from: data, words: words), words: words.isEmpty ? nil : words
                )
                return try client.ownStickers()
            }
            self.picked = nil
            self.words = ""
            return "Your sticker is ready."
        }
    }

    private func remove(_ one: StickerPicture) {
        guard let picture = one.picture else { return }
        state.perform("Removing…") {
            own = try await Sharely.shared.call { client in
                try client.removeOwnSticker(picture: picture)
                return try client.ownStickers()
            }
            return nil
        }
    }
}
