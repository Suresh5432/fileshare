import SwiftUI

/// This phone among the browsers and phones that meet through the server: on the same network,
/// by a code, or in a connection where files go both ways. It is there while a screen or a
/// transfer needs it, and for as long as someone is connected.
@MainActor
final class Rooms: ObservableObject {
    static let shared = Rooms()

    @Published private(set) var state: NearbyState?
    /// Received files that could not be put in the Files app, by their id in the state.
    @Published private(set) var unsaved = Set<String>()
    /// The code the user typed or scanned, to send to whoever has it.
    @Published private(set) var wanted: String?
    /// What just happened, shown for some seconds.
    @Published var word: (text: String, isError: Bool)?

    private var rooms: NearbyRooms?
    private var knownOnly = false
    private var users = Set<UUID>()
    /// The code of this phone, the same while the app runs.
    private lazy var own = newNearbyCode()

    private var people: [NearbyPeer] { state?.peers.filter { $0.link == .connected } ?? [] }
    private var connected: Bool { state?.connection != nil }
    private var busy: Bool { state?.files.contains { $0.status == .waiting || $0.status == .moving } ?? false }

    /// Be there for as long as `user` is. With `receiving`, this phone's own code leads to it.
    func enter(_ user: UUID, receiving: Bool) {
        users.insert(user)
        guard Sharely.shared.serverUrl != nil else { return }
        let code = receiving ? own : wanted
        let known = AppSettings.knownDevicesOnly
        if let rooms, knownOnly == known || connected {
            if rooms.state().code != code { try? rooms.useCode(code: code) }
            return
        }
        rooms?.stop()
        knownOnly = known
        let folder = Sharely.directory("received").path
        guard let opened = try? Sharely.shared.callNow({
            try $0.openNearby(visibility: known ? .contacts : .everyone, code: code, folder: folder)
        }) else { return }
        rooms = opened
        Task { await follow(opened) }
    }

    func leave(_ user: UUID) {
        users.remove(user)
        closeIfIdle()
    }

    /// Send to whoever has this code, or with none only to who is near.
    func seek(_ code: String?) {
        wanted = code
        try? rooms?.useCode(code: code)
    }

    private func closeIfIdle() {
        guard users.isEmpty, !connected, !busy, state?.joining != true else { return }
        rooms?.stop()
        rooms = nil
        wanted = nil
        state = nil
    }

    private func follow(_ rooms: NearbyRooms) async {
        var seen = Set<String>()
        var version: UInt64 = 0
        var said: UInt64 = 0
        while self.rooms === rooms {
            let last = version
            let now = await Self.next(rooms, last, 5000)
            guard self.rooms === rooms else { return }
            version = now.version
            for file in now.files where file.status == .done && seen.insert(file.id).inserted {
                if file.sent { Self.forget(file.path) } else { await keep(file) }
            }
            state = now
            if now.wordNumber != said {
                said = now.wordNumber
                word = (now.word, now.wordIsError)
            }
            closeIfIdle()
        }
    }

    private func keep(_ file: NearbyFile) async {
        if !Sharely.showInFiles(file.path) { unsaved.insert(file.id) }
        await Bell.shared.fileCame(file.fileName, from: file.who)
    }

    /// Waits on a thread that nothing else waits for.
    private nonisolated static func next(_ rooms: NearbyRooms, _ version: UInt64, _ millis: UInt32) async -> NearbyState {
        await withCheckedContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async { done.resume(returning: rooms.nextState(version: version, millis: millis)) }
        }
    }

    /// A copy made only to be sent.
    private static func forget(_ path: String) {
        let folder = URL(fileURLWithPath: path).deletingLastPathComponent()
        let ours = FileManager.default.temporaryDirectory.resolvingSymlinksInPath().path
        if folder.resolvingSymlinksInPath().path.hasPrefix(ours + "/") { try? FileManager.default.removeItem(at: folder) }
    }

    func accept(_ offer: String) { _ = rooms?.accept(offerId: offer) }
    func decline(_ offer: String) { rooms?.decline(offerId: offer) }
    func disconnect(_ peer: String) { rooms?.disconnect(peerId: peer) }
    func part() { rooms?.leaveConnection() }
    func pause(_ file: String, _ on: Bool) { rooms?.setPaused(fileId: file, paused: on) }
    func cancel(_ file: String) { rooms?.cancel(fileId: file) }

    func connect(_ peer: String) { attempt { try $0.connect(peerId: peer) } }
    /// Say yes to someone who asks, and show the connection once it stands.
    func answer(_ peer: String) {
        connect(peer)
        Task {
            for _ in 0..<40 {
                if connected { return Navigator.shared.open(.connection, in: .home) }
                try? await Task.sleep(nanoseconds: 250_000_000)
            }
        }
    }
    func join(_ id: String) { attempt { try $0.joinConnection(id: id) } }
    func again(_ file: String) { attempt { _ = try $0.sendAgain(fileId: file) } }

    private func attempt(_ work: (NearbyRooms) throws -> Void) {
        do {
            guard let rooms else { throw AppError("Sharely is not connected to its server yet. Try again.") }
            try work(rooms)
        } catch {
            word = (describe(error), true)
        }
    }

    /// Send to everyone connected.
    func share(_ files: [PickedFile]) async throws {
        guard !people.isEmpty else { throw AppError("Nobody is connected any more.") }
        for file in files {
            for peer in people {
                // Each its own copy: they do not end at the same time.
                let copy = try await file.copy()
                _ = try rooms?.send(peerId: peer.id, path: copy.path)
            }
        }
    }

    /// Send one file and wait until it is there; for `Outgoing`.
    func sendAndWait(_ path: String, to peer: String, watch: TransferWatch, moved: @escaping (NearbyFile) -> Void) async throws {
        let user = UUID()
        enter(user, receiving: false)
        defer { leave(user) }
        guard let rooms else { throw AppError("Sharely is not connected to its server.") }
        let id = try rooms.send(peerId: peer, path: path)
        var version: UInt64 = 0
        var held = false
        while true {
            let now = await Self.next(rooms, version, 300)
            version = now.version
            if watch.isCancelled() { rooms.cancel(fileId: id) }
            if watch.isPaused() != held && now.files.contains(where: { $0.id == id && $0.status == .moving }) {
                held.toggle()
                rooms.setPaused(fileId: id, paused: held)
            }
            guard let file = now.files.first(where: { $0.id == id }), now.status != .off else { throw AppError("Nearby was turned off.") }
            switch file.status {
            case .done: return
            case .failed, .cancelled: throw AppError(file.error ?? "The transfer was stopped.")
            case .waiting, .moving: moved(file)
            }
        }
    }
}

extension PeerInfo {
    /// Whether a device that was found on the Wi-Fi itself is this one too: that way is faster.
    func isSame(_ other: NearbyPeer) -> Bool {
        guard let name = name ?? saidName else { return false }
        return name == other.name || name == other.username || "\(name) (you)" == other.name
            || other.device.map { name == "\(other.name) (\($0))" } ?? false
    }
}

/// "ABC 234 WXYZ", easier to read out.
func spaced(_ code: String) -> String {
    [code.prefix(3), code.dropFirst(3).prefix(3), code.dropFirst(6)].filter { !$0.isEmpty }.joined(separator: " ")
}

/// One file that goes, or came, through the server's rooms.
struct RoomFileRow: View {
    let file: NearbyFile
    @ObservedObject private var rooms = Rooms.shared

    private var way: String { file.sent ? "To \(file.who)" : "From \(file.who)" }
    private var saved: Bool { !rooms.unsaved.contains(file.id) }

    private var detail: String {
        switch file.status {
        case .waiting: return "\(way) · waiting"
        case .moving: return " / \(formatBytes(file.sizeBytes)) · \(file.paused ? "Paused" : way)"
        case .done: return saved ? "\(way) · \(formatBytes(file.sizeBytes))" : "\(way) · Not in the Files app. Tap Share to save it."
        case .failed: return file.error ?? "Failed"
        case .cancelled: return "\(way) · stopped"
        }
    }

    var body: some View {
        let moving = file.status == .moving
        FileRow(
            name: file.fileName, strong: moving ? formatBytes(file.doneBytes) : nil, detail: detail,
            isError: file.status == .failed || !saved,
            progress: moving && file.sizeBytes > 0 ? Double(file.doneBytes) / Double(file.sizeBytes) : nil
        ) {
            KindBadge(kind: Kind.of(name: file.fileName), size: 60)
        } end: {
            switch file.status {
            case .waiting, .moving:
                if moving {
                    Button { rooms.pause(file.id, !file.paused) } label: { Image(systemName: file.paused ? "play.fill" : "pause.fill") }
                        .accessibilityLabel("\(file.paused ? "Go on with" : "Pause") \(file.fileName)")
                }
                Button { rooms.cancel(file.id) } label: { Image(systemName: "xmark") }.accessibilityLabel("Stop \(file.fileName)")
            case .done:
                if file.sent {
                    Image(systemName: "checkmark").foregroundStyle(Color.sharely).accessibilityHidden(true)
                } else {
                    ShareLink(item: URL(fileURLWithPath: file.path)) { Text("Share") }.buttonStyle(PillStyle())
                }
            case .failed, .cancelled:
                if file.sent && file.inConnection { Button("Try again") { rooms.again(file.id) }.buttonStyle(PillStyle()) }
            }
        }
    }
}

/// Files that someone unknown offers through the server, and people who want to connect.
struct RoomQuestions: View {
    @ObservedObject private var rooms = Rooms.shared

    static func any(_ state: NearbyState?) -> Bool {
        guard let state else { return false }
        return !state.offers.isEmpty || state.peers.contains { $0.link == .asks }
    }

    var body: some View {
        let peers = rooms.state?.peers ?? []
        ForEach(peers.filter { $0.link == .asks }, id: \.id) { peer in
            question("\(peer.name) wants to connect", nil, "Then files go both ways without asking each time, until one of you leaves.") {
                Button("Connect") { rooms.answer(peer.id) }.buttonStyle(PillStyle(strong: true))
                Button("Decline") { rooms.disconnect(peer.id) }.buttonStyle(PillStyle())
            }
        }
        ForEach(rooms.state?.offers ?? [], id: \.id) { offer in
            let known = peers.first { $0.id == offer.peerId }?.username != nil
            question(
                "\(offer.from) wants to send you a file", "\(offer.fileName) · \(formatBytes(offer.sizeBytes))",
                known
                    ? "They are signed in under this name, and not one of your friends."
                    : "You do not know this device, and nothing proves the name it gives."
            ) {
                Button("Accept") { rooms.accept(offer.id) }.buttonStyle(PillStyle(strong: true))
                Button("Decline") { rooms.decline(offer.id) }.buttonStyle(PillStyle())
            }
        }
    }

    private func question<Buttons: View>(
        _ title: String, _ what: String?, _ note: String, @ViewBuilder buttons: () -> Buttons
    ) -> some View {
        Card {
            VStack(alignment: .leading, spacing: 10) {
                Text(title).font(.headline)
                if let what { Text(what) }
                Text(note).font(.footnote)
                HStack { buttons() }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(16)
        }
    }
}

/// This phone's code, for a sender on another network or with another kind of device.
struct ReceiveCode: View {
    @ObservedObject private var rooms = Rooms.shared
    @State private var open = false

    var body: some View {
        if let code = rooms.state?.code {
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Your code").font(.footnote).foregroundStyle(.secondary)
                            Text(spaced(code)).font(.title2.bold().monospaced()).textSelection(.enabled)
                        }
                        Spacer()
                        Button(open ? "Hide QR" : "Show QR") { open.toggle() }.buttonStyle(PillStyle())
                    }
                    if open, let url = rooms.state?.codeUrl { QrImage(text: url).frame(maxWidth: 260).frame(maxWidth: .infinity) }
                    Text("Someone on another network can scan or type it to send to you.").font(.footnote).foregroundStyle(.secondary)
                }
                .padding(14)
            }
        }
    }
}

/// Where a sender types that code.
struct SeekCode: View {
    @ObservedObject private var rooms = Rooms.shared
    @State private var typed = ""

    private var code: String? {
        if case .room(let code)? = readNearbyCode(text: typed) { return code }
        return nil
    }

    var body: some View {
        Card {
            VStack(alignment: .leading, spacing: 10) {
                Text("On another network?").font(.body.weight(.semibold))
                if let wanted = rooms.wanted {
                    Text("Looking for \(spaced(wanted)). Their picture appears above.")
                    Button("Stop looking") {
                        typed = ""
                        rooms.seek(nil)
                    }
                    .buttonStyle(PillStyle())
                } else {
                    TextField("The code on their Receive screen", text: $typed)
                        .textFieldStyle(.roundedBorder)
                        .textInputAutocapitalization(.characters)
                        .autocorrectionDisabled()
                    Button("Find them") { rooms.seek(code) }.buttonStyle(PillStyle()).disabled(code == nil)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
        }
    }
}
