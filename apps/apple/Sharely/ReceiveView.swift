import SwiftUI

/// Being there for devices nearby, file after file, while the Receive screen is open.
@MainActor
final class Incoming: ObservableObject {
    static let shared = Incoming()

    struct Arrived: Identifiable {
        let id = UUID()
        let url: URL
        let from: String
    }

    @Published private(set) var waiting = false
    /// How far the file that is coming in is, from 0 to 1.
    @Published private(set) var progress: Double?
    @Published var arrived: [Arrived] = []
    /// The other end of a transfer nobody vouched for.
    @Published var stranger: ShareSummary?
    @Published private(set) var problem: String?
    private var watch: TransferWatch?
    private var leaving = false

    func start() {
        leaving = false
        guard !waiting else { return }
        waiting = true
        problem = nil
        Task {
            await listen()
            waiting = false
            progress = nil
            watch = nil
            // The rule changed, or the screen was opened again, while it stopped.
            if !leaving && problem == nil { start() }
        }
    }

    /// No longer wait. A file that is coming in still does.
    func leave() {
        leaving = true
        if progress == nil { watch?.cancel() }
    }

    /// Wait anew, by a changed rule.
    func again() {
        if progress == nil { watch?.cancel() }
    }

    func cancel() { watch?.cancel() }

    private func listen() async {
        // The same all the while, so a sender with several files knows this device again.
        let device = randomBytes(16)
        let folder = Sharely.directory("received").path
        var failures = 0
        while !leaving {
            progress = nil
            let knownOnly = AppSettings.knownDevicesOnly
            var extraTime: ExtraTime?
            let watch = TransferWatch(listener: Fraction { [weak self] part in self?.progress = part })
            self.watch = watch
            let began = Date()
            do {
                extraTime = ExtraTime { watch.cancel() }
                let summary = try await Sharely.shared.wait { client -> ShareSummary in
                    try knownOnly
                        ? client.receiveFileFromKnownDevices(outputDirectory: folder, deviceId: device, watch: watch)
                        : client.receiveFile(outputDirectory: folder, deviceId: device, watch: watch)
                }
                failures = 0
                problem = nil
                let from = summary.peerContactName ?? (knownOnly ? "one of your devices" : "a device nearby")
                arrived.insert(Arrived(url: URL(fileURLWithPath: summary.path), from: from), at: 0)
                if !knownOnly && summary.peerContactName == nil { stranger = summary }
            } catch {
                if watch.isCancelled() {
                    // Stopped by hand or by iOS in the background; the screen starts it again.
                    if UIApplication.shared.applicationState != .active { leaving = true }
                } else {
                    // One sender who is refused or drops out does not end it for the next.
                    failures = Date().timeIntervalSince(began) < 1 ? failures + 1 : 0
                    problem = describe(error)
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

private final class Fraction: TransferListener, @unchecked Sendable {
    private let tell: @MainActor (Double) -> Void
    init(_ tell: @escaping @MainActor (Double) -> Void) { self.tell = tell }

    func progress(progress: TransferProgress) {
        let (tell, part) = (tell, progress.fraction)
        Task { @MainActor in tell(part) }
    }
}

/// What arrives: from devices nearby, from the inbox and straight over the internet.
struct ReceiveView: View {
    private let sharely = Sharely.shared
    @ObservedObject private var nav = Navigator.shared
    @ObservedObject private var incoming = Incoming.shared
    @StateObject private var state = ActionState()
    @AppStorage(AppSettings.knownDevicesOnlyKey) private var knownOnly = true
    @State private var inbox: [MailboxEntry] = []
    @State private var requests = DirectRequests.waiting
    @State private var name = ""
    @Environment(\.scenePhase) private var phase

    var body: some View {
        NavigationStack {
            page
                .navigationTitle("Receive")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { nav.over = nil } } }
        }
        .tint(Color.sharely)
        .onAppear { incoming.start() }
        .onDisappear { incoming.leave() }
        .stayLit(incoming.waiting)
        .onChange(of: phase) { now in if now == .active { incoming.start() } }
        .onChange(of: knownOnly) { _ in incoming.again() }
        .task { await look() }
        .onReceive(NotificationCenter.default.publisher(for: .mailboxChanged)) { _ in Task { await look() } }
        .onReceive(NotificationCenter.default.publisher(for: .directRequestsChanged)) { _ in requests = DirectRequests.waiting }
    }

    private var page: some View {
        Page {
            Card { Radar(looking: incoming.waiting).padding(8) }
            Text(incoming.waiting ? "Ready to receive" : "Not waiting").font(.title2.bold())
            Hint("On the other phone, tap Send, pick files and tap your picture. Both need the same Wi-Fi, and Sharely open.")
            if let progress = incoming.progress {
                Card {
                    CardRow(title: "Receiving", detail: "\(Int(progress * 100)) %", progress: progress) {
                        Badge(symbol: "tray.and.arrow.down", back: Color(hex: 0xDFF5E8), ink: Color(hex: 0x0B6B38))
                    } end: {
                        Button { incoming.cancel() } label: { Image(systemName: "xmark") }.accessibilityLabel("Stop receiving")
                    }
                }
            }
            if let problem = incoming.problem { Hint(problem, isError: true) }
            if !incoming.waiting { Button("Try again") { incoming.start() }.buttonStyle(PillStyle()) }
            if state.busy || state.message != nil {
                Card { VStack(spacing: 8) { StatusLine(state: state) }.padding(14) }
            }
            ForEach(requests) { request in offer(request) }
            waitingFiles
            arrivedFiles
            strangerPart
            Card {
                Toggle(isOn: $knownOnly) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("Only from people I know").font(.body.weight(.semibold))
                        Text(knownOnly ? "Your devices, friends and contacts" : "Anyone on this Wi-Fi can send to you now")
                            .font(.footnote)
                            .foregroundStyle(knownOnly ? Color.secondary : Color.red)
                    }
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
            Heading("Waiting for you")
            Rows(inbox) { entry in
                CardRow(
                    title: "From \(entry.senderName ?? "an unknown device")",
                    detail: formatBytes(entry.sizeBytes) + (entry.senderName == nil ? " · Add the sender as a contact first" : "")
                ) { KindBadge(kind: .files) } end: {
                    Button("Save") { fetch(entry) }.buttonStyle(PillStyle()).disabled(state.busy || entry.senderName == nil)
                }
            }
        }
    }

    @ViewBuilder
    private var arrivedFiles: some View {
        if !incoming.arrived.isEmpty {
            Heading("Just arrived")
            Rows(incoming.arrived) { one in
                CardRow(
                    title: one.url.lastPathComponent,
                    detail: "From \(one.from)" + (PickedFile.size(of: one.url).map { " · \(formatBytes($0))" } ?? "")
                ) { KindBadge(kind: Kind.of(name: one.url.lastPathComponent)) } end: {
                    ShareLink(item: one.url) { Text("Save") }.buttonStyle(PillStyle())
                }
            }
            Hint("Tap Save to keep a file in Photos or Files, or to pass it on.")
        }
    }

    @ViewBuilder
    private var strangerPart: some View {
        if let stranger = incoming.stranger {
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Do you know who sent it?").font(.headline)
                    Text("Check that the other device shows the same code. Then you can save them as a contact:").font(.footnote)
                    Text(stranger.peerFingerprint).bold().textSelection(.enabled)
                    TextField("Their name", text: $name).textFieldStyle(.roundedBorder)
                    HStack {
                        Button("Codes match, save") { save(stranger) }
                            .buttonStyle(PillStyle(strong: true))
                            .disabled(state.busy || name.trimmingCharacters(in: .whitespaces).isEmpty)
                        Button("Not now") { incoming.stranger = nil }.buttonStyle(PillStyle())
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(16)
            }
        }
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
        incoming.arrived.insert(.init(url: URL(fileURLWithPath: summary.path), from: from), at: 0)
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

    private func fetch(_ entry: MailboxEntry) {
        state.perform("Downloading…") {
            let folder = Sharely.directory("received").path
            let watch = state.watchTransfer("Downloading")
            let summary = try await sharely.wait {
                try $0.receiveFromMailbox(shareId: entry.shareId, outputDirectory: folder, watch: watch)
            }
            inbox.removeAll { $0.shareId == entry.shareId }
            got(summary, from: entry.senderName ?? "a device")
            return "Received."
        }
    }

    private func save(_ stranger: ShareSummary) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        state.perform("Saving…") {
            let contact = try await sharely.call {
                try $0.savePeerAsContact(deviceId: stranger.peerDeviceId, name: name, verified: true)
            }
            incoming.stranger = nil
            self.name = ""
            return "\(contact.name) is in your contacts now."
        }
    }
}
