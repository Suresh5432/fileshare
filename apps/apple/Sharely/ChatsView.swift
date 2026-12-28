import SwiftUI
import UIKit

private func clock(_ unix: Int64) -> String {
    Date(timeIntervalSince1970: TimeInterval(unix)).formatted(date: .omitted, time: .shortened)
}

private func day(_ unix: Int64) -> String {
    Date(timeIntervalSince1970: TimeInterval(unix)).formatted(date: .abbreviated, time: .omitted)
}

/// The time today, the day before that.
private func lastTime(_ unix: Int64) -> String {
    let date = Date(timeIntervalSince1970: TimeInterval(unix))
    return Calendar.current.isDateInToday(date) ? clock(unix) : date.formatted(date: .numeric, time: .omitted)
}

private func inWords(_ message: ChatMessage?) -> String {
    guard let message else { return "No messages yet" }
    let said: String
    if message.deleted {
        said = "Message deleted"
    } else if let text = message.text {
        said = text
    } else if let sticker = message.sticker {
        said = sticker.words.map { "Sticker: \($0)" } ?? "Sticker"
    } else if let file = message.file {
        said = "File: \(file.name)"
    } else {
        said = "Written before this device joined"
    }
    return message.mine ? "You: \(said)" : said
}

private func about(_ chat: ChatInfo) -> String {
    if let group = chat.group {
        let joined = group.members.filter(\.accepted)
        if joined.count <= 1 { return "Nobody else has joined yet" }
        return joined.map { $0.isMe ? "you" : $0.name }.joined(separator: ", ")
    }
    if chat.blocked { return "Blocked" }
    if chat.online { return "Online" }
    return chat.lastOnline.map { "Last online \(day($0)), \(clock($0))" } ?? "Friend"
}

/// Chats with friends and in groups.
struct ChatsView: View {
    @ObservedObject private var chats = Chats.shared
    @StateObject private var state = ActionState()
    @State private var sheet: ChatSheet?
    @State private var search = ""
    @State private var only = Only.all
    @AppStorage(AppSettings.favouriteChatsKey) private var favouriteKeys = ""

    private enum Only: String, CaseIterable { case all = "All", unread = "Unread", groups = "Groups" }

    private var favourites: Set<String> { Set(favouriteKeys.split(separator: "\n").map(String.init)) }

    private func toggleFavourite(_ chat: ChatInfo) {
        favouriteKeys = favourites.symmetricDifference([chat.key]).sorted().joined(separator: "\n")
    }

    /// Favourites first, each part in the order the chats come.
    private func shown(_ all: [ChatInfo]) -> [ChatInfo] {
        let fits = all.filter { chat in
            let named = search.isEmpty || chat.name.localizedCaseInsensitiveContains(search)
            switch only {
            case .all: return named
            case .unread: return named && chat.unread > 0
            case .groups: return named && chat.group != nil
            }
        }
        let first = favourites
        return fits.filter { first.contains($0.key) } + fits.filter { !first.contains($0.key) }
    }

    var body: some View {
        CardForm {
            if let known = chats.list {
                if !known.chats.isEmpty {
                    Section {
                        Picker("Show", selection: $only) {
                            ForEach(Only.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                        }
                        .pickerStyle(.segmented)
                    }
                }
                Section {
                    let listed = shown(known.chats)
                    if known.chats.isEmpty {
                        Text("No chats yet. Add a friend under People, or start a group.")
                    } else if listed.isEmpty {
                        Text(!search.isEmpty ? "No chat with that name here." : only == .unread ? "Everything is read." : "No groups yet.")
                            .foregroundStyle(.secondary)
                    }
                    ForEach(listed, id: \.key) { chat in
                        Button { chats.open = chat.key } label: { row(chat) }
                            .foregroundStyle(.primary)
                            .contextMenu {
                                Button { toggleFavourite(chat) } label: {
                                    let on = favourites.contains(chat.key)
                                    Label(on ? "No favourite any more" : "Keep at the top", systemImage: on ? "heart.slash" : "heart")
                                }
                            }
                    }
                }
                Section { Button("Find a public group") { sheet = .findGroup } }
            } else {
                Text("Sign in to chat with friends and share files with them.")
                Button("Sign in or create an account") { Navigator.shared.open(.account) }
            }
            Section { StatusLine(state: state) }
        }
        .searchable(text: $search)
        .toolbar {
            ToolbarItemGroup(placement: .navigationBarTrailing) {
                if chats.list != nil {
                    Button { sheet = .settings } label: { Image(systemName: "gearshape") }.accessibilityLabel("Chat settings")
                    Button { sheet = .newGroup } label: { Label("New group", systemImage: "plus").labelStyle(.titleAndIcon) }
                        .buttonStyle(PillStyle(strong: true))
                }
            }
        }
        .task {
            do { try await chats.look() } catch { state.show(describe(error), error: true) }
            // iOS shows its question only once, whatever the answer was.
            if chats.list != nil { _ = await Notices.ask() }
        }
        .navigationDestination(isPresented: Binding(get: { chats.open != nil }, set: { if !$0 { chats.open = nil } })) {
            RoomView(key: chats.open ?? chats.last).id(chats.open ?? chats.last)
        }
        .sheet(item: $sheet) { $0 }
    }

    private func row(_ chat: ChatInfo) -> some View {
        HStack(spacing: 12) {
            Face(avatar: chat.avatar, name: chat.name, size: 50, online: chat.online)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 4) {
                    if favourites.contains(chat.key) {
                        Image(systemName: "heart.fill").font(.caption).foregroundStyle(Color.sharely).accessibilityLabel("Favourite")
                    }
                    Text(chat.name).font(.headline).lineLimit(1)
                }
                Text(inWords(chat.last)).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 0)
            VStack(alignment: .trailing, spacing: 5) {
                if let last = chat.last { Text(lastTime(last.atUnix)).font(.caption).foregroundStyle(.secondary) }
                HStack(spacing: 5) {
                    if chat.muted { Image(systemName: "bell.slash").font(.caption).accessibilityLabel("Muted") }
                    if chat.unread > 0 {
                        Text(chat.unread > 99 ? "99+" : "\(chat.unread)")
                            .font(.caption.bold())
                            .foregroundStyle(.white)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(Color(hex: 0xC62647), in: Capsule())
                            .accessibilityLabel("\(chat.unread) unread")
                    }
                }
            }
        }
        .contentShape(Rectangle())
    }
}

/// One chat: its messages, and writing in it.
struct RoomView: View {
    let key: String
    private let sharely = Sharely.shared
    @ObservedObject private var chats = Chats.shared
    @ObservedObject private var unsent = Unsent.shared
    @AppStorage(AppSettings.chatLookKey) private var look = 0
    @StateObject private var state = ActionState()
    @State private var messages: [ChatMessage] = []
    @State private var more = false
    @State private var sheet: ChatSheet?
    @State private var picking = false
    @State private var choosing: ChatMessage?
    @State private var editing: ChatMessage?
    @State private var editText = ""
    @State private var sure: Sure?
    /// What is typed in each chat, kept while the user looks at another one.
    private static var drafts: [String: String] = [:]
    @State private var draft = ""
    /// Up to where this screen told the server that messages are read.
    @State private var read: Int64 = 0

    private var chat: ChatInfo? { chats.list?.chats.first { $0.key == key } }

    var body: some View {
        asks
            .sheet(item: $sheet) { $0 }
            .fileImporter(isPresented: $picking, allowedContentTypes: [.item]) { result in
                if case .success(let url) = result {
                    sheet = .file(url, to: chat?.name ?? "this chat") { send(file: url) }
                }
            }
            .onAppear { draft = Self.drafts[key] ?? "" }
            .onChange(of: draft) { Self.drafts[key] = $0 }
            .task(id: chats.changes) { await load() }
    }

    // In parts, since Swift gives up on expressions that are too long.
    private var conversation: some View {
        ScrollViewReader { reader in
            ScrollView {
                LazyVStack(spacing: 6) {
                    if more { Button("Show older messages") { older() }.disabled(state.busy) }
                    if messages.isEmpty, let chat { Text("Say hello to \(chat.name).").foregroundStyle(.secondary).padding(24) }
                    ForEach(Array(messages.enumerated()), id: \.element.id) { at, message in
                        let before = at > 0 ? messages[at - 1] : nil
                        VStack(spacing: 6) {
                            if before.map({ day($0.atUnix) != day(message.atUnix) }) ?? true {
                                Text(day(message.atUnix)).font(.caption).foregroundStyle(.secondary).padding(6)
                            }
                            Bubble(
                                message: message, seen: message.id <= (chat?.seen ?? 0),
                                named: chat?.group != nil && !message.mine && before?.sender != message.sender,
                                menu: { choosing = message }, save: { save(message, $0) }, decline: { decline($0) }
                            )
                        }
                        .id(message.id)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
            }
            .onChange(of: messages.last?.id) { last in
                if let last { reader.scrollTo(last, anchor: .bottom) }
            }
        }
    }

    private var framed: some View {
        conversation
            .background { backdrop.ignoresSafeArea() }
            .safeAreaInset(edge: .bottom) { foot }
            .navigationTitle(chat?.name ?? "Chat")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar(.hidden, for: .tabBar)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    if let chat {
                        HStack(spacing: 8) {
                            Face(avatar: chat.avatar, name: chat.name, size: 32, online: chat.online)
                            VStack(alignment: .leading, spacing: 0) {
                                Text(chat.name).font(.headline).lineLimit(1)
                                Text(about(chat)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                            }
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
                ToolbarItem(placement: .navigationBarTrailing) { if let chat { menu(chat) } }
            }
    }

    private var backdrop: some View {
        let colors: [Color]
        switch look {
        case 1: colors = [Color(hex: 0x38BDF8).opacity(0.28), Color(hex: 0x3350E0).opacity(0.26)]
        case 2: colors = [Color(hex: 0xFB923C).opacity(0.28), Color(hex: 0xDB2777).opacity(0.24)]
        case 3: colors = [Color(hex: 0x4ADE80).opacity(0.26), Color(hex: 0x0D9488).opacity(0.28)]
        default: colors = [.clear, .clear]
        }
        return ZStack {
            Color.page
            LinearGradient(colors: colors, startPoint: .topLeading, endPoint: .bottomTrailing)
        }
    }

    /// What did not go, to try again.
    private var failed: some View {
        ForEach(unsent.list.filter { $0.chat == key }) { one in
            HStack {
                Text("Not sent: \(one.what). \(one.why)").font(.footnote).foregroundStyle(.red)
                Spacer(minLength: 8)
                Button("Try again") { unsent.again(one, state) }.disabled(state.busy)
                Button { unsent.forget(one) } label: { Image(systemName: "xmark") }.accessibilityLabel("Forget it")
            }
            .font(.footnote)
        }
    }

    private var asks: some View {
        framed
            .confirmationDialog("Message", isPresented: shown($choosing), titleVisibility: .hidden, presenting: choosing) { choices($0) }
            .alert("Edit message", isPresented: shown($editing), presenting: editing) { message in
                TextField("Message", text: $editText)
                Button("Save") {
                    let (key, text) = (key, editText)
                    state.change("Saving…") { try $0.editChatMessage(key: key, messageId: message.messageId, text: text) }
                }
                Button("Cancel", role: .cancel) {}
            }
            .confirmationDialog(sure?.title ?? "", isPresented: shown($sure), titleVisibility: .visible, presenting: sure) { asked in
                Button(asked.yes, role: .destructive) { state.change("Working…", asked.action) }
            } message: { Text($0.text) }
    }

    @ViewBuilder
    private var foot: some View {
        VStack(alignment: .leading, spacing: 6) {
            StatusLine(state: state)
            failed
            if let chat, !chat.canWrite {
                Text(chat.blocked ? "You blocked them. Unblock them in the menu to write." : "Only the admin can write in this group.")
                    .font(.footnote)
                    .frame(maxWidth: .infinity)
            } else if chat != nil {
                HStack(alignment: .bottom, spacing: 12) {
                    Button { picking = true } label: { Image(systemName: "paperclip") }
                        .accessibilityLabel("Send a file")
                        .disabled(state.busy)
                    Button {
                        sheet = .stickers(emoji: { draft += $0 }, sticker: { send($0) })
                    } label: { Image(systemName: "face.smiling") }
                        .accessibilityLabel("Stickers and emoji")
                    TextField("Message", text: $draft, axis: .vertical)
                        .lineLimit(1...5)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        .background(Color.quiet, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
                    Button { sendText() } label: { Image(systemName: "arrow.up.circle.fill") }
                        .accessibilityLabel("Send")
                        .disabled(state.busy || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                .font(.title3)
            }
        }
        .padding(12)
        .background(Color.card.ignoresSafeArea())
    }

    @ViewBuilder
    private func choices(_ message: ChatMessage) -> some View {
        let writes = chat?.canWrite ?? false
        if writes { Button("React") { sheet = .reactions(key: key, message: message, state: state) } }
        if !message.mine, let sticker = message.sticker, let picture = sticker.picture {
            Button("Keep this sticker") {
                state.perform("Keeping the sticker…") {
                    _ = try await sharely.call { try $0.addOwnSticker(picture: picture, words: sticker.words) }
                    return "It is with your stickers now."
                }
            }
        }
        if let text = message.text {
            Button("Copy") { UIPasteboard.general.string = text }
            if message.mine && writes {
                Button("Edit") {
                    editText = text
                    editing = message
                }
            }
        }
        Button("Delete for me", role: .destructive) {
            state.change("Deleting…") { try $0.deleteChatMessage(messageId: message.messageId, everyone: false) }
        }
        if message.mine {
            Button("Delete for everyone", role: .destructive) {
                state.change("Deleting…") { try $0.deleteChatMessage(messageId: message.messageId, everyone: true) }
            }
        }
    }

    private func menu(_ chat: ChatInfo) -> some View {
        let key = key
        return Menu {
            if let group = chat.group { Button("Group members") { sheet = .group(group.groupId) } }
            Button(chat.muted ? "Unmute notifications" : "Mute notifications") {
                state.change("Saving…") { client in
                    var settings = try client.chatSettings()
                    settings.muted.removeAll { $0 == key }
                    if !chat.muted { settings.muted.append(key) }
                    try client.setChatSettings(settings: settings)
                }
            }
            Button("Chat settings") { sheet = .settings }
            Button("Clear chat", role: .destructive) {
                sure = Sure(title: "Clear this chat?", text: "It is emptied for you only.", yes: "Clear") { try $0.clearChat(key: key) }
            }
            if let group = chat.group {
                if group.isAdmin {
                    Button("Delete group", role: .destructive) {
                        sure = Sure(title: "Delete \(group.name)?", text: "The group and its chat go for everyone.", yes: "Delete") {
                            try $0.deleteSharedGroup(groupId: group.groupId)
                        }
                    }
                } else {
                    Button("Leave group", role: .destructive) {
                        sure = Sure(title: "Leave \(group.name)?", text: "You no longer get what is sent in it.", yes: "Leave") {
                            try $0.leaveGroup(groupId: group.groupId, userId: nil)
                        }
                    }
                }
            } else {
                if chat.blocked {
                    Button("Unblock") { state.change("Unblocking…") { try $0.setBlocked(userId: key, blocked: false) } }
                } else {
                    Button("Block", role: .destructive) {
                        sure = Sure(
                            title: "Block \(chat.name)?",
                            text: "Neither of you can send to the other or see when the other is online until you unblock them.",
                            yes: "Block"
                        ) { try $0.setBlocked(userId: key, blocked: true) }
                    }
                }
                Button("Remove friend", role: .destructive) {
                    sure = Sure(title: "Remove \(chat.name)?", text: "The chat goes for both of you.", yes: "Remove") {
                        try $0.removePerson(userId: key)
                    }
                }
            }
        } label: {
            Image(systemName: "ellipsis.circle").accessibilityLabel("Chat menu")
        }
    }

    private func load() async {
        let key = key
        do {
            let newest = try await sharely.call { try $0.chatMessages(key: key, before: nil) }
            // Older ones that were loaded stay if nothing is missing between the two.
            let first = newest.messages.first?.id ?? Int64.max
            let joined = newest.more && messages.contains { $0.id >= first }
            let kept = joined ? messages.filter { $0.id < first } : []
            if kept.isEmpty { more = newest.more }
            messages = kept + newest.messages
            if let last = newest.messages.last?.id, last > read, (chat?.unread ?? 0) > 0,
               UIApplication.shared.applicationState == .active {
                read = last
                try await sharely.call { try $0.markChatRead(key: key, id: last) }
                // So the counts go too.
                try await chats.look()
            }
        } catch {
            if !Task.isCancelled { state.show(describe(error), error: true) }
        }
    }

    private func older() {
        let (key, first) = (key, messages.first?.id)
        state.perform("Loading…") {
            let page = try await sharely.call { try $0.chatMessages(key: key, before: first) }
            messages = page.messages + messages
            more = page.more
            return nil
        }
    }

    private func sendText() {
        let (key, text) = (key, draft)
        state.perform("Sending…") {
            try await sharely.call { try $0.sendChatText(key: key, text: text) }
            // What was typed stays if it did not go.
            if draft == text { draft = "" }
            try await chats.look()
            return nil
        }
    }

    private func send(_ sticker: StickerPicture) {
        let key = key
        sheet = nil
        unsent.send("the sticker", to: key, state) { try $0.sendChatSticker(key: key, sticker: sticker) }
    }

    private func send(file url: URL) {
        let key = key
        unsent.send(url.lastPathComponent, to: key, state) { client in
            let source = try Sharely.copyPicked(url)
            defer { try? FileManager.default.removeItem(at: source.deletingLastPathComponent()) }
            try client.sendChatFile(key: key, sourcePath: source.path, chunkSize: chunkSize)
        }
    }

    private func decline(_ share: Data) {
        state.change("Declining…", said: "It is not taken on this phone.") { try $0.dismissMailboxShare(shareId: share) }
    }

    private func save(_ message: ChatMessage, _ share: Data) {
        state.perform("Receiving…") {
            try await chats.receive(share) { client, folder in
                try client.receiveChatFile(sender: message.sender, shareId: share, outputDirectory: folder, watch: nil)
            }
            return "Saved in the Files app, in the folder Sharely."
        }
    }
}

/// Something to be asked about first, since it cannot be undone.
private struct Sure {
    let title: String
    let text: String
    let yes: String
    let action: (SharelyClient) throws -> Void
}

/// Whether there is something to show; closing takes it away.
func shown<T>(_ value: Binding<T?>) -> Binding<Bool> {
    Binding(get: { value.wrappedValue != nil }, set: { if !$0 { value.wrappedValue = nil } })
}

private struct Bubble: View {
    let message: ChatMessage
    let seen: Bool
    let named: Bool
    let menu: () -> Void
    let save: (Data) -> Void
    let decline: (Data) -> Void
    @AppStorage(AppSettings.chatSizeKey) private var size = 1

    private var loose: Bool { message.sticker != nil && !message.deleted }
    private var ink: Color { message.mine && !loose ? .white : .primary }

    var body: some View {
        VStack(alignment: message.mine ? .trailing : .leading, spacing: 2) {
            VStack(alignment: .leading, spacing: 3) {
                if named { Text(message.senderName).font(.caption.bold()).foregroundStyle(Color.sharely) }
                content
                Text("\(message.edited ? "Edited · " : "")\(clock(message.atUnix))\(ticks)")
                    .font(.caption2)
                    .accessibilityLabel("\(clock(message.atUnix))\(message.mine ? (seen ? ", seen" : ", sent") : "")")
            }
            .foregroundStyle(ink)
            .padding(.horizontal, loose ? 0 : 13)
            .padding(.vertical, loose ? 0 : 8)
            .background {
                if !loose {
                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                        .fill(message.mine ? AnyShapeStyle(Color(red: 0.23, green: 0.32, blue: 0.93)) : AnyShapeStyle(Color.card))
                }
            }
            .frame(maxWidth: 300, alignment: message.mine ? .trailing : .leading)
            .onLongPressGesture { if !message.deleted { menu() } }
            .accessibilityAction(named: "React, edit or delete") { if !message.deleted { menu() } }
            if !message.reactions.isEmpty {
                Button(action: menu) {
                    Text(reactions)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 2)
                        .background(Color.card, in: Capsule())
                }
                .accessibilityLabel(message.reactions.map { "\($0.name) \($0.emoji)" }.joined(separator: ", "))
            }
        }
        .frame(maxWidth: .infinity, alignment: message.mine ? .trailing : .leading)
    }

    /// Each emoji once, with how many chose it.
    private var reactions: String {
        Dictionary(grouping: message.reactions, by: \.emoji)
            .map { ($0.key, $0.value.count) }
            .sorted { $0.0 < $1.0 }
            .map { $0.1 > 1 ? "\($0.0) \($0.1)" : $0.0 }
            .joined(separator: " ")
    }

    private var letters: Font {
        switch size {
        case 0: return .subheadline
        case 2: return .title3
        default: return .body
        }
    }

    private var ticks: String {
        guard message.mine, !message.deleted else { return "" }
        return seen ? " ✓✓" : " ✓"
    }

    @ViewBuilder
    private var content: some View {
        if message.deleted {
            Text("Message deleted").italic()
        } else if let text = message.text {
            Text(text).font(letters)
        } else if let sticker = message.sticker {
            if let image = Pictures.sticker(sticker) {
                Image(uiImage: image).resizable().scaledToFit().frame(width: 150, height: 155)
                    .accessibilityLabel("Sticker\(sticker.words.map { ": \($0)" } ?? "")")
            } else {
                Text("A sticker from a newer Sharely. Update Sharely to see it.").italic()
            }
        } else if let file = message.file {
            Text(file.name)
            Text(formatBytes(file.sizeBytes)).font(.footnote)
            if let path = file.savedPath, FileManager.default.fileExists(atPath: path) {
                ShareLink(item: URL(fileURLWithPath: path)) { Label("Open or save", systemImage: "square.and.arrow.up") }
            } else if let share = file.waitingShare {
                HStack(spacing: 20) {
                    Button("Save") { save(share) }.bold()
                    Button("Decline") { decline(share) }
                }
            }
        } else {
            Text("Written before this device joined the account.").italic()
        }
    }
}
