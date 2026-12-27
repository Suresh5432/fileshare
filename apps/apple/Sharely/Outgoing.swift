import Photos
import SwiftUI

/// A file the user chose, in Files, in Photos or shared from another app.
struct PickedFile: Identifiable, Equatable {
    enum Source {
        case file(URL)
        case photo(PHAsset, PHAssetResource)
    }

    let id: String
    let name: String
    /// Photos does not tell it before the picture is copied out.
    var size: UInt64?
    var source: Source

    static func == (one: PickedFile, other: PickedFile) -> Bool { one.id == other.id && one.size == other.size }

    var kind: Kind { Kind.of(name: name) }

    init(_ url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        id = url.absoluteString
        name = url.lastPathComponent
        size = Self.size(of: url)
        source = .file(url)
    }

    /// Nil for a picture that has no file, which should not happen.
    init?(_ asset: PHAsset) {
        let all = PHAssetResource.assetResources(for: asset)
        // As the user edited it, else as it was taken.
        let wanted: [PHAssetResourceType] = asset.mediaType == .video ? [.fullSizeVideo, .video] : [.fullSizePhoto, .photo]
        guard let resource = wanted.compactMap({ type in all.first { $0.type == type } }).first ?? all.first else { return nil }
        // An edited picture is called "FullSizeRender"; the user knows it by its first name.
        let first = all.first { $0.type == .photo || $0.type == .video } ?? resource
        let stem = (first.originalFilename as NSString).deletingPathExtension
        let ending = (resource.originalFilename as NSString).pathExtension
        id = asset.localIdentifier
        name = ending.isEmpty ? stem : "\(stem).\(ending)"
        size = nil
        source = .photo(asset, resource)
    }

    /// A copy in a folder of its own, which the caller removes.
    func copy() async throws -> URL {
        switch source {
        case .file(let url):
            return try await Task.detached { try Sharely.copyPicked(url) }.value
        case .photo(_, let resource):
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let target = folder.appendingPathComponent(name)
            let options = PHAssetResourceRequestOptions()
            // It may be kept in iCloud only.
            options.isNetworkAccessAllowed = true
            do {
                try await withCheckedThrowingContinuation { (done: CheckedContinuation<Void, Error>) in
                    PHAssetResourceManager.default().writeData(for: resource, toFile: target, options: options) { error in
                        if let error { done.resume(throwing: error) } else { done.resume() }
                    }
                }
            } catch {
                try? FileManager.default.removeItem(at: folder)
                throw error
            }
            return target
        }
    }

    static func size(of url: URL) -> UInt64? {
        (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize.map { UInt64($0) }
    }
}

/// The files chosen so far; it outlives a visit to another screen.
@MainActor
final class Selection: ObservableObject {
    static let shared = Selection()
    @Published var files: [PickedFile] = []

    func holds(_ id: String) -> Bool { files.contains { $0.id == id } }

    func remove(_ id: String) { files.removeAll { $0.id == id } }

    func add(_ urls: [URL]) {
        for file in urls.map({ PickedFile($0) }) where !holds(file.id) { files.append(file) }
    }

    func toggle(_ asset: PHAsset) {
        if holds(asset.localIdentifier) {
            remove(asset.localIdentifier)
        } else if let file = PickedFile(asset) {
            files.append(file)
        }
    }

    /// Such as "3 selected · 12.6 MB"; the size only when it is known of all.
    var size: UInt64? {
        let sizes = files.compactMap(\.size)
        return sizes.count == files.count && !files.isEmpty ? sizes.reduce(0, +) : nil
    }
}

/// Whom a nearby device has to prove to be.
enum Trust {
    case mine
    case contact(Data)
    case anyone
}

/// Who a file goes to, and which way.
enum Receiver {
    /// A device on this network that waits for files; `device` is what it calls itself meanwhile.
    case nearby(name: String, avatar: UInt16?, device: Data, address: String, trust: Trust)
    /// A browser or phone that was met through the server, on this network or by a code.
    case room(name: String, avatar: UInt16?, peer: String, known: Bool)
    /// A friend or a group; it shows in their chat.
    case chat(name: String, avatar: UInt16?, key: String)
    case contact(ContactInfo)
    case contacts(RecipientGroupInfo)
    case myDevices
    /// Straight to one device over the internet, past the server.
    case direct(name: String, device: Data)

    var name: String {
        switch self {
        case .nearby(let name, _, _, _, _), .chat(let name, _, _), .direct(let name, _), .room(let name, _, _, _): return name
        case .contact(let contact): return contact.name
        case .contacts(let group): return group.name
        case .myDevices: return "My other devices"
        }
    }

    var isStranger: Bool {
        switch self {
        case .nearby(_, _, _, _, .anyone), .room(_, _, _, false): return true
        default: return false
        }
    }

    /// The same for the same receiver, however often it is looked up.
    var id: String {
        switch self {
        case .nearby(_, _, let device, _, _): return "nearby-\(device.hex)"
        case .room(_, _, let peer, _): return "room-\(peer)"
        case .chat(_, _, let key): return "chat-\(key)"
        case .contact(let contact): return "contact-\(contact.contactId.hex)"
        case .contacts(let group): return "contacts-\(group.groupId.hex)"
        case .myDevices: return "mine"
        case .direct(_, let device): return "direct-\(device.hex)"
        }
    }

    var avatar: UInt16? {
        switch self {
        case .nearby(_, let avatar, _, _, _), .chat(_, let avatar, _), .room(_, let avatar, _, _): return avatar
        default: return nil
        }
    }
}

/// One file for one receiver.
struct OutgoingFile: Identifiable {
    enum Stage { case waiting, sending, sent, failed, stopped }

    let id: Int
    var file: PickedFile
    let to: Receiver
    /// When it was asked for.
    var at = Date()
    var stage = Stage.waiting
    var done: UInt64 = 0
    var note: String?

    var fraction: Double {
        guard let size = file.size, size > 0 else { return 0 }
        return stage == .sent ? 1 : min(1, Double(done) / Double(size))
    }
}

/// The files being sent now, one after another.
@MainActor
final class Outgoing: ObservableObject {
    static let shared = Outgoing()

    /// Those of one receiver go before those of the next.
    @Published private(set) var files: [OutgoingFile] = []
    @Published private(set) var running = false
    @Published private(set) var bytesPerSecond: UInt64 = 0
    /// Whether the file that is on its way is held back.
    @Published private(set) var paused = false
    private var watch: TransferWatch?
    private var meter: Meter?

    var people: [Receiver] {
        var seen = Set<String>()
        return files.map(\.to).filter { seen.insert($0.id).inserted }
    }

    /// Whose turn it is, or was last.
    var to: Receiver? {
        (files.first { $0.stage == .sending } ?? files.first { $0.stage == .waiting } ?? files.last)?.to
    }

    var sent: Int { files.filter { $0.stage == .sent }.count }
    var total: UInt64 { files.reduce(0) { $0 + ($1.file.size ?? 0) } }
    var done: UInt64 { files.reduce(0) { $0 + ($1.stage == .sent ? $1.file.size ?? 0 : $1.done) } }

    /// False if something is still on its way.
    func start(_ picked: [PickedFile], to receivers: [Receiver]) -> Bool {
        guard !picked.isEmpty, !receivers.isEmpty, !running else { return false }
        files = receivers.flatMap { to in picked.map { ($0, to) } }.enumerated().map {
            OutgoingFile(id: $0.offset, file: $0.element.0, to: $0.element.1)
        }
        run()
        return true
    }

    /// More files for everyone who gets some.
    func add(_ picked: [PickedFile]) {
        more(people.flatMap { to in picked.map { ($0, to) } })
    }

    /// The same files for one more receiver. False if they get them already.
    func invite(_ receiver: Receiver) -> Bool {
        guard !files.isEmpty, !people.contains(where: { $0.id == receiver.id }) else { return false }
        let going = files.filter { $0.stage != .stopped }
        var seen = Set<String>()
        let wanted = (going.isEmpty ? files : going).map(\.file).filter { seen.insert($0.id).inserted }
        more(wanted.map { ($0, receiver) })
        return true
    }

    private func more(_ new: [(PickedFile, Receiver)]) {
        guard !new.isEmpty else { return }
        let first = (files.map(\.id).max() ?? -1) + 1
        let all = files + new.enumerated().map { OutgoingFile(id: first + $0.offset, file: $0.element.0, to: $0.element.1) }
        var order: [String] = []
        for one in all where !order.contains(one.to.id) { order.append(one.to.id) }
        files = order.flatMap { id in all.filter { $0.to.id == id } }
        run()
    }

    func retry() {
        for at in files.indices where files[at].stage == .failed || files[at].stage == .stopped {
            files[at] = OutgoingFile(id: files[at].id, file: files[at].file, to: files[at].to)
        }
        run()
    }

    func stop(_ id: Int) {
        guard let at = files.firstIndex(where: { $0.id == id }) else { return }
        if files[at].stage == .sending { watch?.cancel() }
        if files[at].stage == .waiting { files[at].stage = .stopped }
    }

    /// Hold the file that is on its way, or let it go on.
    func pause(_ on: Bool) {
        guard files.contains(where: { $0.stage == .sending }) else { return }
        watch?.setPaused(paused: on)
        if !on { meter?.rest() }
        paused = on
        bytesPerSecond = 0
    }

    func stopAll() {
        for at in files.indices where files[at].stage == .waiting { files[at].stage = .stopped }
        watch?.cancel()
    }

    private func change(_ id: Int, _ what: (inout OutgoingFile) -> Void) {
        if let at = files.firstIndex(where: { $0.id == id }) { what(&files[at]) }
    }

    private func run() {
        guard !running else { return }
        running = true
        let extraTime = ExtraTime { [weak self] in self?.stopAll() }
        Task {
            while let next = files.first(where: { $0.stage == .waiting }) { await send(next) }
            extraTime.end()
            running = false
            paused = false
            bytesPerSecond = 0
            watch = nil
            meter = nil
            // It stands in the chat too.
            try? await Chats.shared.look()
        }
    }

    private func send(_ next: OutgoingFile) async {
        let (id, to) = (next.id, next.to)
        let again = files.contains { $0.to.id == to.id && $0.stage == .sent }
        let meter = Meter { [weak self] done, _, speed in
            self?.change(id) { if $0.stage == .sending { $0.done = min(done, $0.file.size ?? done) } }
            if let speed, self?.paused == false { self?.bytesPerSecond = speed }
        }
        let watch = TransferWatch(listener: meter)
        self.watch = watch
        self.meter = meter
        paused = false
        change(id) { $0.stage = .sending }
        do {
            let copy = try await next.file.copy()
            defer { try? FileManager.default.removeItem(at: copy.deletingLastPathComponent()) }
            let size = PickedFile.size(of: copy)
            change(id) { $0.file.size = size ?? $0.file.size }
            var note: String?
            if case .room(_, _, let peer, _) = to {
                try await Rooms.shared.sendAndWait(copy.path, to: peer, watch: watch) { [weak self] now in
                    self?.change(id) { $0.done = now.doneBytes }
                    self?.bytesPerSecond = now.bytesPerSecond
                }
            } else {
                note = try await Sharely.shared.wait { try Self.deliver($0, copy.path, to, again, watch) }
            }
            let said = note
            change(id) {
                $0.stage = .sent
                $0.note = said
            }
            // Someone else may still have to get the same one, now or by an invitation.
            if case .file(let url) = next.file.source, let kept = SharedFiles.shared.sentButKept(url) {
                for at in files.indices where files[at].file.id == next.file.id { files[at].file.source = .file(kept) }
            }
        } catch {
            let stopped = watch.isCancelled()
            change(id) {
                $0.stage = stopped ? .stopped : .failed
                $0.note = stopped ? nil : Self.why(error, to)
            }
        }
    }

    private static func why(_ error: Error, _ to: Receiver) -> String {
        let said = describe(error)
        guard case .nearby(let name, _, _, _, _) = to, said.contains("os error") else { return said }
        return "Lost the connection to \(name). Ask them to keep Receive open, then try again."
    }

    /// Blocks until the file is there, or handed to the uploader.
    private nonisolated static func deliver(
        _ client: SharelyClient, _ path: String, _ to: Receiver, _ again: Bool, _ watch: TransferWatch
    ) throws -> String? {
        let staging = Sharely.directory("mailbox-staging").path
        switch to {
        case .room: throw AppError("This one is sent through the rooms.")
        case .chat(_, _, let key):
            try client.sendChatFile(key: key, sourcePath: path, chunkSize: chunkSize, watch: watch)
            return nil
        case .direct(_, let device):
            _ = try client.sendFileOverInternet(
                sourcePath: path, chunkSize: chunkSize, deviceId: device, timeoutSeconds: DirectRequests.senderWaits, watch: watch
            )
            return nil
        case .contact(let contact):
            _ = try client.sendToContactInBackground(
                sourcePath: path, chunkSize: chunkSize, contactId: contact.contactId, stagingDirectory: staging
            )
        case .contacts(let group):
            _ = try client.sendToGroupInBackground(
                sourcePath: path, chunkSize: chunkSize, groupId: group.groupId, stagingDirectory: staging
            )
        case .myDevices:
            _ = try client.sendToOwnDevicesInBackground(sourcePath: path, chunkSize: chunkSize, stagingDirectory: staging)
        case .nearby(let name, _, let device, let first, let trust):
            let address = again ? try find(client, device, name, watch) : first
            let share = randomBytes(16)
            switch trust {
            case .mine:
                _ = try client.sendFileToOwnDevice(
                    sourcePath: path, chunkSize: chunkSize, shareId: share, peerAddress: address, watch: watch
                )
            case .contact(let id):
                _ = try client.sendFileToContact(
                    sourcePath: path, chunkSize: chunkSize, shareId: share, peerAddress: address, contactId: id, watch: watch
                )
            case .anyone:
                _ = try client.sendFile(
                    sourcePath: path, chunkSize: chunkSize, shareId: share, peerAddress: address, watch: watch
                )
            }
            return nil
        }
        return "Uploading in the background"
    }

    /// Where a nearby device waits now: it makes ready anew after each file.
    private nonisolated static func find(
        _ client: SharelyClient, _ device: Data, _ name: String, _ watch: TransferWatch
    ) throws -> String {
        let until = Date().addingTimeInterval(12)
        while Date() < until && !watch.isCancelled() {
            if let peer = try client.discoverPeers(timeoutMs: 400).first(where: { $0.deviceId == device }) { return peer.address }
        }
        throw AppError("\(name) is no longer waiting for files. Ask them to tap Receive again.")
    }
}

/// Turns a transfer's progress into bytes and a speed, a few times a second.
final class Meter: TransferListener, @unchecked Sendable {
    private let tell: @MainActor (UInt64, UInt64, UInt64?) -> Void
    private let lock = NSLock()
    private var began: Date?
    private var from: UInt64 = 0
    private var shown = Date.distantPast

    init(_ tell: @escaping @MainActor (UInt64, UInt64, UInt64?) -> Void) { self.tell = tell }

    /// The time it was held back does not count.
    func rest() {
        lock.lock()
        began = nil
        lock.unlock()
    }

    func progress(progress: TransferProgress) {
        lock.lock()
        let now = Date()
        // What the other device had already took no time, so it does not count.
        if began == nil {
            began = now
            from = progress.bytesDone
        }
        let last = progress.chunksDone == progress.chunkCount
        guard last || now.timeIntervalSince(shown) > 0.2 else {
            lock.unlock()
            return
        }
        shown = now
        let took = now.timeIntervalSince(began ?? now)
        let moved = progress.bytesDone > from ? progress.bytesDone - from : 0
        lock.unlock()
        let speed = took < 0.1 ? nil : UInt64(Double(moved) / took)
        let (tell, done, total) = (tell, progress.bytesDone, progress.totalBytes)
        Task { @MainActor in tell(done, total, speed) }
    }
}
