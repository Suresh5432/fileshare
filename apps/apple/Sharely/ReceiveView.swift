import SwiftUI

/// Being there for devices nearby, file after file, while the Receive screen is open.
@MainActor
final class Incoming: ObservableObject {
    static let shared = Incoming()

    struct Arrived: Identifiable {
        let id = UUID()
        let url: URL
        var from: String
        /// The sender's device, when it is no contact: `Met` may know whose it is.
        let stranger: Data?
        /// Whether the Files app shows it too.
        let inFiles: Bool
        let at = Date()

        init(_ summary: ShareSummary, from: String) {
            url = URL(fileURLWithPath: summary.path)
            self.from = from
            stranger = summary.peerContactName == nil && summary.peerDeviceId.count == 16 ? summary.peerDeviceId : nil
            inFiles = Sharely.showInFiles(summary.path)
        }
    }

    /// How far the file is that is coming in. The sender tells its name at the end.
    struct Moving {
        let done: UInt64
        let total: UInt64
        let bytesPerSecond: UInt64
        var fraction: Double { total == 0 ? 0 : min(1, Double(done) / Double(total)) }
    }

    @Published private(set) var waiting = false
    @Published private(set) var moving: Moving?
    /// Whether that file is held back.
    @Published private(set) var paused = false
    @Published var arrived: [Arrived] = []
    @Published private(set) var problem: String?
    private var watch: TransferWatch?
    /// What this device calls itself while it waits. The same all the while, so a sender with
    /// several files knows it again, and this device its own.
    let device = randomBytes(16)
    private var leaving = false

    func start() {
        leaving = false
        guard !waiting else { return }
        waiting = true
        problem = nil
        Task {
            await listen()
            waiting = false
            moving = nil
            paused = false
            watch = nil
            // The rule changed, or the screen was opened again, while it stopped.
            if !leaving && problem == nil { start() }
        }
    }

    /// No longer wait. A file that is coming in still does.
    func leave() {
        leaving = true
        if moving == nil { cancel() }
    }

    /// Wait anew, by a changed rule.
    func again() {
        if moving == nil { cancel() }
    }

    /// Hold the file that is coming in, or let it go on.
    func pause(_ on: Bool) {
        guard moving != nil else { return }
        watch?.setPaused(paused: on)
        paused = on
    }

    func cancel() {
        watch?.cancel()
        // Whoever waits for an answer gets one.
        Asking.shared.reply(false)
    }

    private func listen() async {
        let device = self.device
        let folder = Sharely.directory("received").path
        var failures = 0
        while !leaving {
            moving = nil
            paused = false
            let knownOnly = AppSettings.knownDevicesOnly
            var extraTime: ExtraTime?
            let watch = TransferWatch(listener: Meter { [weak self] done, total, speed in
                guard let self else { return }
                self.moving = Moving(done: done, total: total, bytesPerSecond: speed ?? self.moving?.bytesPerSecond ?? 0)
            })
            self.watch = watch
            let began = Date()
            do {
                extraTime = ExtraTime {
                    watch.cancel()
                    Asking.shared.reply(false)
                }
                let summary = try await Sharely.shared.wait { client -> ShareSummary? in
                    try knownOnly
                        ? client.receiveFileFromKnownDevices(outputDirectory: folder, deviceId: device, watch: watch)
                        : client.receiveFileAsking(outputDirectory: folder, deviceId: device, asker: Asker(), watch: watch)
                }
                failures = 0
                problem = nil
                // Nothing when the user declined it.
                guard let summary else {
                    extraTime?.end()
                    continue
                }
                let from = summary.peerContactName ?? (knownOnly ? "one of your devices" : "a device nearby")
                let one = Arrived(summary, from: from)
                arrived.insert(one, at: 0)
                await Bell.shared.fileCame(one.url.lastPathComponent, from: from)
            } catch {
                if watch.isCancelled() {
                    // Stopped by hand or by iOS in the background; the screen starts it again.
                    if UIApplication.shared.applicationState != .active { leaving = true }
                } else {
                    // One sender who is refused or drops out does not end it for the next.
                    failures = Date().timeIntervalSince(began) < 1 ? failures + 1 : 0
                    let said = describe(error)
                    problem = knownOnly && said.contains("not trusted")
                        ? "A device you do not know tried to send, and was refused. To let it, choose Everyone under \"Who can send to you\"."
                        : said
                    if failures == 3 {
                        extraTime?.end()
                        return
                    }
                }
            }
            extraTime?.end()
        }
    }
}

/// What arrives: from devices nearby, from the inbox and straight over the internet.
struct ReceiveView: View {
    private let sharely = Sharely.shared
    @ObservedObject private var nav = Navigator.shared
    @ObservedObject private var incoming = Incoming.shared
    @ObservedObject private var chats = Chats.shared
    @ObservedObject private var myself = Myself.shared
    @ObservedObject private var met = Met.shared
    /// Whom the user was offered as a friend and answered about.
    @State private var asked = Set<String>()
    /// The list outlives the screen; only what came since it was opened is news.
    @State private var openedAt = Date()
    @StateObject private var state = ActionState()
    @AppStorage(AppSettings.knownDevicesOnlyKey) private var knownOnly = false
    /// Also those who come through the server: browsers, and phones on other networks.
    @ObservedObject private var rooms = Rooms.shared
    @State private var here = UUID()
    private var fromRooms: [NearbyFile] {
        (rooms.state?.files ?? []).filter { !$0.sent && Double($0.at) >= openedAt.timeIntervalSince1970 - 1 }
    }
    private var direct: Bool { incoming.moving != nil || !arrived.isEmpty }
    @State private var inbox: [MailboxEntry] = []
    /// What the user is asked about deleting.
    @State private var deleting: [MailboxEntry] = []
    private var savable: [MailboxEntry] { inbox.filter { $0.senderName != nil } }
    @State private var requests = DirectRequests.waiting
    @Environment(\.scenePhase) private var phase

    var body: some View {
        NavigationStack {
            page
                .navigationTitle(connected ? "Connected" : "Receive")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Close") { nav.over = nil } }
                    ToolbarItem(placement: .navigationBarTrailing) {
                        if !arrived.isEmpty {
                            Button { passOn() } label: { Label("Send to more", systemImage: "plus").labelStyle(.titleAndIcon) }
                                .buttonStyle(PillStyle(strong: true))
                        }
                    }
                }
        }
        .tint(Color.sharely)
        .onAppear {
            incoming.start()
            rooms.enter(here, receiving: true)
        }
        .onDisappear {
            incoming.leave()
            rooms.leave(here)
        }
        .stayLit(incoming.waiting)
        .onChange(of: phase) { now in if now == .active { incoming.start() } }
        .onChange(of: knownOnly) { _ in
            incoming.again()
            rooms.enter(here, receiving: true)
        }
        .task { await look() }
        .task(id: incoming.arrived.count) { await met.look(incoming.arrived.compactMap(\.stranger)) }
        .onReceive(NotificationCenter.default.publisher(for: .mailboxChanged)) { _ in Task { await look() } }
        .onReceive(NotificationCenter.default.publisher(for: .directRequestsChanged)) { _ in requests = DirectRequests.waiting }
    }

    private var page: some View {
        Page {
            if direct {
                transfer
            } else if connected {
                throughRooms
            } else {
                Card { Radar(looking: incoming.waiting).padding(8) }
                Text(incoming.waiting ? "Ready to receive" : "Not waiting").font(.title2.bold())
                Hint("On the other phone, tap Send, pick files and tap your picture. Both need the same Wi-Fi, and Sharely open.")
            }
            AskAboutFile()
            RoomQuestions()
            if let problem = incoming.problem { Hint(problem, isError: true) }
            if !incoming.waiting { Button("Try again") { incoming.start() }.buttonStyle(PillStyle()) }
            if state.busy || state.message != nil {
                Card { VStack(spacing: 8) { StatusLine(state: state) }.padding(14) }
            }
            ForEach(requests) { request in offer(request) }
            waitingFiles
            if !fromRooms.isEmpty { Rows(fromRooms) { RoomFileRow(file: $0) } }
            arrivedFiles
            ReceiveCode()
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Who can send to you").font(.body.weight(.semibold))
                    WhoCanSend(knownOnly: $knownOnly)
                }
                .padding(14)
            }
        }
    }

    private func offer(_ request: DirectRequest) -> some View {
        Card {
            VStack(alignment: .leading, spacing: 10) {
                Text("\(request.name) wants to send you a file").font(.headline)
                Text("It comes straight from their device over the internet. Keep Sharely open until it has arrived.").font(.footnote)
                HStack {
                    Button("Accept") { accept(request) }.buttonStyle(PillStyle(strong: true)).disabled(state.busy)
                    Button("Not now") { DirectRequests.remove(request) }.buttonStyle(PillStyle())
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(16)
        }
    }

    @ViewBuilder
    private var waitingFiles: some View {
        if !inbox.isEmpty {
            Heading(text: "Waiting for you") {
                if savable.count > 1 { Button("Save all") { fetch(savable) }.disabled(state.busy) }
            }
            Rows(inbox) { entry in
                let from = "From \(entry.senderName ?? "an unknown device")"
                CardRow(
                    title: entry.fileName ?? from,
                    detail: [
                        entry.fileName == nil ? nil : from, formatBytes(entry.sizeBytes),
                        entry.senderName == nil ? "Add the sender as a contact first" : nil,
                    ].compactMap { $0 }.joined(separator: " · ")
                ) { KindBadge(kind: entry.fileName.map(Kind.of(name:)) ?? .files) } end: {
                    if entry.senderName != nil {
                        Button("Save") { fetch([entry]) }.buttonStyle(PillStyle()).disabled(state.busy)
                    }
                    Button { deleting = [entry] } label: { Image(systemName: "trash") }
                        .accessibilityLabel("Delete \(entry.fileName ?? "this file")")
                        .disabled(state.busy)
                }
            }
            .confirmationDialog(
                deleting.count == 1 ? "Delete \(deleting[0].fileName ?? "this file")?" : "Delete all \(deleting.count) files?",
                isPresented: Binding(get: { !deleting.isEmpty }, set: { if !$0 { deleting = [] } }), titleVisibility: .visible
            ) {
                let chosen = deleting
                Button("Delete", role: .destructive) { delete(chosen) }
            } message: { Text("What was not saved on this phone cannot be brought back from here.") }
            if inbox.count > 1 { Button("Delete all", role: .destructive) { deleting = inbox }.disabled(state.busy) }
        }
    }

    /// A stranger goes by the name of their account, or what their device calls itself.
    private var arrived: [Incoming.Arrived] {
        incoming.arrived.filter { $0.at >= openedAt }.map { one in
            guard let name = one.stranger.flatMap({ met.people[$0.hex] })?.name else { return one }
            var named = one
            named.from = name
            return named
        }
    }

    /// Who just sent something and could become a friend with one tap.
    private var strangers: [MetPerson] {
        let people = Set((chats.list?.people.people ?? []).map(\.userId))
        var seen = Set<String>()
        return arrived.compactMap { one in one.stranger.flatMap { met.people[$0.hex] } }.filter { one in
            guard let account = one.userId, !people.contains(account), !asked.contains(account) else { return false }
            return seen.insert(account).inserted
        }
    }
    private var connected: Bool { direct || !fromRooms.isEmpty }

    /// The same as `transfer` for files that come through the server.
    private var throughRooms: some View {
        let files = fromRooms
        let moving = files.filter { $0.status == .moving || $0.status == .waiting }
        let done = files.filter { $0.status == .done }.count
        let speed = moving.reduce(UInt64(0)) { $0 + $1.bytesPerSecond }
        var seen = Set<String>()
        let senders = files.filter { seen.insert($0.who).inserted }
        return ConnectedCard(
            from: senders.map { Party(name: $0.who, avatar: $0.avatar) },
            to: [Party(name: "You", avatar: myself.profile?.avatar)],
            moving: !moving.isEmpty, symbol: moving.isEmpty && done > 0 ? "checkmark" : "square.and.arrow.down",
            status: !moving.isEmpty ? "Receiving files" : done > 0 ? "Received. Ready for more files" : "Not received",
            items: "\(done) of \(files.count)", size: formatBytes(files.reduce(UInt64(0)) { $0 + $1.sizeBytes }),
            speed: moving.isEmpty ? "–" : speed > 0 ? "\(formatBytes(speed))/s" : "…"
        ) { EmptyView() }
    }

    /// Signed in, and no friend yet.
    private var roomStrangers: [NearbyPeer] {
        (rooms.state?.peers ?? []).filter { peer in
            guard let name = peer.username, peer.kind == .stranger, !peer.isFriend, !asked.contains(name) else { return false }
            return fromRooms.contains { $0.peerId == peer.id }
        }
    }

    private func sender(_ name: String) -> Party {
        Party(name: name.prefix(1).uppercased() + name.dropFirst(), avatar: chats.list?.people.people.first { $0.name == name }?.avatar)
    }

    /// Who sends to the user, and how far it is.
    private var transfer: some View {
        let now = incoming.moving
        let here = arrived.reduce(UInt64(0)) { $0 + (PickedFile.size(of: $1.url) ?? 0) }
        let speed = now.map { $0.bytesPerSecond > 0 ? "\(formatBytes($0.bytesPerSecond))/s" : "…" }
        return ConnectedCard(
            from: [arrived.first.map { sender($0.from) } ?? Party(name: "Sender")],
            to: [Party(name: "You", avatar: myself.profile?.avatar)],
            moving: now != nil,
            symbol: now == nil ? "checkmark" : "square.and.arrow.down",
            status: now == nil ? "Received. Ready for more files" : "Receiving files",
            items: "\(arrived.count + (now == nil ? 0 : 1))",
            size: now.map { "\(formatBytes($0.done)) / \(formatBytes($0.total))" } ?? formatBytes(here),
            speed: speed ?? "Done"
        ) { EmptyView() }
    }

    @ViewBuilder
    private var arrivedFiles: some View {
        ForEach(roomStrangers, id: \.id) { peer in
            AddFriend(person: MetPerson(deviceId: Data(), userId: nil, name: peer.username ?? peer.name, avatar: peer.avatar)) {
                asked.insert(peer.username ?? "")
            }
        }
        if direct {
            Heading(text: "Details") { NavigationLink("View all") { HistoryView().navigationTitle("Files") } }
            if let now = incoming.moving {
                Card {
                    FileRow(
                        name: "Receiving a file", strong: formatBytes(now.done), detail: " / \(formatBytes(now.total))\(incoming.paused ? " · Paused" : "")", progress: now.fraction
                    ) {
                        Badge(symbol: "tray.and.arrow.down", back: Color(hex: 0xDFF5E8), ink: Color(hex: 0x0B6B38), size: 60)
                    } end: {
                        Button { incoming.pause(!incoming.paused) } label: { Image(systemName: incoming.paused ? "play.fill" : "pause.fill") }
                            .accessibilityLabel(incoming.paused ? "Go on" : "Pause")
                        Button { incoming.cancel() } label: { Image(systemName: "xmark") }.accessibilityLabel("Stop receiving")
                    }
                }
            }
            ForEach(senders, id: \.self) { from in
                let files = arrived.filter { $0.from == from }
                Card {
                    PartyLine(party: sender(from), at: files.first?.at ?? Date())
                    ForEach(files) { one in
                        Divider().padding(.horizontal, 14)
                        FileRow(name: one.url.lastPathComponent, detail: PickedFile.size(of: one.url).map(formatBytes) ?? "") {
                            FilePicture(file: PickedFile(one.url), size: 60)
                        } end: {
                            ShareLink(item: one.url) { Text("Share") }.buttonStyle(PillStyle())
                        }
                    }
                }
            }
            if arrived.contains(where: \.inFiles) { Hint("Saved by itself in the Files app, in the folder Sharely") }
            ForEach(strangers, id: \.userId) { one in
                AddFriend(person: one) { asked.insert(one.userId ?? "") }
            }
            if arrived.contains(where: { !$0.inFiles }) {
                Hint("Not every file could be put in the Files app. Tap Share to save it.", isError: true)
            }
        }
    }

    private var senders: [String] {
        var seen = Set<String>()
        return arrived.map(\.from).filter { seen.insert($0).inserted }
    }

    /// The files that came, for more people.
    private func passOn() {
        Selection.shared.files = arrived.map { PickedFile($0.url) }
        nav.send(at: .to)
    }

    private func look() async {
        guard sharely.serverUrl != nil else { return }
        do {
            let all = try await sharely.call { client in
                try client.ownAccount() == nil ? [] : client.mailboxInbox()
            }
            // A synced folder's files open from the folder.
            inbox = all.filter { $0.folderTitle == nil }
        } catch {
            if !Task.isCancelled { state.show(describe(error), error: true) }
        }
    }

    private func got(_ summary: ShareSummary, from: String) {
        let one = Incoming.Arrived(summary, from: from)
        incoming.arrived.insert(one, at: 0)
        Task { await Bell.shared.fileCame(one.url.lastPathComponent, from: from) }
    }

    private func accept(_ request: DirectRequest) {
        state.perform("Connecting to \(request.name)…") {
            DirectRequests.remove(request)
            guard request.isCurrent else { throw AppError("\(request.name) no longer waits. Ask them to send it again.") }
            let folder = Sharely.directory("received").path
            let watch = state.watchTransfer("Receiving", cancelled: "Cancelled. Ask \(request.name) to send it again if you want it.")
            let summary = try await sharely.wait {
                try $0.receiveFileOverInternet(outputDirectory: folder, timeoutSeconds: DirectRequests.receiverWaits, watch: watch)
            }
            got(summary, from: request.name)
            return "Received."
        }
    }

    private func fetch(_ entries: [MailboxEntry]) {
        state.perform("Downloading…") {
            let folder = Sharely.directory("received").path
            let watch = state.watchTransfer("Downloading")
            var failed: Error?
            for entry in entries {
                do {
                    let summary = try await sharely.wait {
                        try $0.receiveFromMailbox(shareId: entry.shareId, outputDirectory: folder, watch: watch)
                    }
                    inbox.removeAll { $0.shareId == entry.shareId }
                    got(summary, from: entry.senderName ?? "a device")
                } catch {
                    // One that failed stays in the inbox and does not hold up the others.
                    if watch.isCancelled() { throw error }
                    failed = error
                }
            }
            if let failed { throw failed }
            return "Received."
        }
    }

    /// Take files off the inbox without saving them.
    private func delete(_ entries: [MailboxEntry]) {
        state.perform("Deleting…") {
            for entry in entries {
                try await sharely.call { try $0.dismissMailboxShare(shareId: entry.shareId) }
                inbox.removeAll { $0.shareId == entry.shareId }
            }
            return nil
        }
    }
}
