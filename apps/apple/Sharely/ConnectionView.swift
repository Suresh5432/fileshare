import SwiftUI

/// Phones and browsers that send to each other without asking each time.
struct ConnectionView: View {
    @ObservedObject private var rooms = Rooms.shared
    @ObservedObject private var myself = Myself.shared
    @StateObject private var action = ActionState()
    @State private var here = UUID()
    @State private var typed = ""
    @State private var inviting = false
    @State private var picking = false

    private var people: [NearbyPeer] { rooms.state?.peers.filter { $0.link == .connected } ?? [] }
    private var id: String? {
        if case .connection(let id)? = readNearbyCode(text: typed) { return id }
        return nil
    }

    var body: some View {
        VStack(spacing: 0) {
            Page {
                RoomQuestions()
                if let state = rooms.state {
                    if people.isEmpty { looking(state) } else { together(state) }
                } else {
                    Hint(Sharely.shared.serverUrl == nil ? "Choose a server under Me, Account and settings first." : "…")
                }
            }
            if !people.isEmpty {
                HStack(spacing: 12) {
                    Button { rooms.part() } label: { Label("Leave", systemImage: "xmark") }.buttonStyle(BigButtonStyle(look: .quiet))
                    Button { picking = true } label: { Label("Add files", systemImage: "paperplane.fill") }.buttonStyle(BigButtonStyle(look: .send))
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
            }
        }
        .background(Color.page.ignoresSafeArea())
        .navigationTitle(people.isEmpty ? "Connect" : "Connected")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .navigationBarTrailing) { if people.isEmpty { ScanButton() } } }
        .stayLit(!people.isEmpty)
        .onAppear { rooms.enter(here, receiving: false) }
        .onDisappear { rooms.leave(here) }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            guard case .success(let urls) = result, !urls.isEmpty else { return }
            action.perform("Getting the files ready…") {
                try await rooms.share(urls.map { PickedFile($0) })
                return nil
            }
        }
    }

    @ViewBuilder
    private func looking(_ state: NearbyState) -> some View {
        Card {
            Radar(peers: state.peers.map { peer in OnRadar(id: peer.id, name: peer.name, avatar: peer.avatar) { rooms.connect(peer.id) } }, looking: true)
                .padding(8)
        }
        Hint(state.peers.isEmpty
            ? "Open Sharely on the other phone, or sharely.shop on a computer, on the same Wi-Fi."
            : "Tap a picture to connect. Then files go both ways, without asking each time.")
        let asked = state.peers.filter { $0.link == .asked }
        if !asked.isEmpty {
            Rows(asked) { peer in
                CardRow(title: peer.name, detail: "Waiting for them to accept") { Face(avatar: peer.avatar, name: peer.name, size: 44) } end: {
                    Button("Take back") { rooms.disconnect(peer.id) }.buttonStyle(PillStyle())
                }
            }
        }
        Card {
            VStack(alignment: .leading, spacing: 10) {
                Text("Join with an ID").font(.body.weight(.semibold))
                Text("Anyone in a connection can show you its ID or QR code, also from another network.")
                    .font(.footnote).foregroundStyle(.secondary)
                TextField("Connection ID", text: $typed)
                    .textFieldStyle(.roundedBorder)
                    .textInputAutocapitalization(.characters)
                    .autocorrectionDisabled()
                Button(state.joining ? "Looking for it…" : "Join") { if let id { rooms.join(id) } }
                    .buttonStyle(PillStyle())
                    .disabled(id == nil || state.joining)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
        }
    }

    @ViewBuilder
    private func together(_ state: NearbyState) -> some View {
        let files = state.files.filter(\.inConnection)
        let moving = files.filter { $0.status == .moving || $0.status == .waiting }
        let done = files.filter { $0.status == .done }.count
        let speed = moving.reduce(UInt64(0)) { $0 + $1.bytesPerSecond }
        let held = !moving.isEmpty && moving.allSatisfy(\.paused)
        let status = held ? "Paused" : "Files are on their way"
        let symbol = held ? "pause.fill" : "square.and.arrow.up"
        ConnectedCard(
            from: [Party(name: "You", avatar: myself.profile?.avatar)],
            to: people.map { Party(name: $0.name, avatar: $0.avatar) },
            moving: !moving.isEmpty && !held, symbol: moving.isEmpty ? "checkmark" : symbol,
            status: moving.isEmpty ? "Connected to \(namesOf(people.map(\.name)))" : status,
            items: "\(done) of \(files.count)", size: formatBytes(files.reduce(UInt64(0)) { $0 + $1.sizeBytes }),
            speed: moving.isEmpty || held ? "–" : speed > 0 ? "\(formatBytes(speed))/s" : "…"
        ) { EmptyView() }
        if action.busy || action.isError { StatusLine(state: action) }
        if let id = state.connection { invitation(id, state.connectionUrl) }
        Heading("In this connection")
        Rows(people) { peer in
            CardRow(title: peer.name, detail: peer.device) { Face(avatar: peer.avatar, name: peer.name, size: 44) } end: {
                Button { rooms.disconnect(peer.id) } label: { Image(systemName: "xmark") }
                    .accessibilityLabel("End the connection with \(peer.name)")
            }
        }
        Heading("Files")
        if files.isEmpty {
            Hint("Nothing yet. Whatever anyone adds goes to everyone, and is saved by itself.")
        } else {
            Rows(files) { RoomFileRow(file: $0) }
        }
    }

    private func invitation(_ id: String, _ url: String?) -> some View {
        Card {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Connection ID").font(.footnote).foregroundStyle(.secondary)
                        Text(spaced(id)).font(.title2.bold().monospaced()).textSelection(.enabled)
                    }
                    Spacer()
                    Button(inviting ? "Hide" : "Invite") { inviting.toggle() }.buttonStyle(PillStyle())
                }
                if inviting {
                    if let url { QrImage(text: url).frame(maxWidth: 260).frame(maxWidth: .infinity) }
                    Text("Others scan this, or type the ID under Connect. Everyone here sends to everyone.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            }
            .padding(14)
        }
    }
}
