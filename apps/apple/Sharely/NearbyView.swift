import SwiftUI

/// Who a nearby send may go to; the other device must prove it is one of them.
private enum Target: Hashable {
    case own
    case contact(Data)
    case anyone
}

/// Direct transfer to a device on the same network, without the server.
struct NearbyView: View {
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @State private var picking = false
    @State private var picked: URL?
    @State private var peers: [PeerInfo] = []
    @State private var selectedPeer: String?
    @State private var received: URL?
    @State private var hasAccount = false
    @State private var contacts: [ContactInfo] = []
    @State private var target: Target = .anyone
    @State private var knownOnly = AppSettings.knownDevicesOnly
    /// A device met in an unchecked transfer, which can be saved as a contact.
    @State private var unknownPeer: ShareSummary?
    @State private var peerName = ""

    var body: some View {
        GlassForm {
            SharedFilesSection(picked: $picked)
            Section("Send to a nearby device") {
                Button("Choose file") { picking = true }.disabled(state.busy)
                if let picked { Text(picked.lastPathComponent).font(.footnote) }
                Picker("Send to", selection: $target) {
                    if hasAccount { Text("My other devices").tag(Target.own) }
                    ForEach(contacts, id: \.contactId) { contact in
                        Text(contact.name).tag(Target.contact(contact.contactId))
                    }
                    Text("Anyone (not checked)").tag(Target.anyone)
                }
                if target == .anyone {
                    Text("The file goes to whichever device answers at that address. Compare the fingerprint afterwards, or add the person as a contact first.")
                        .font(.footnote)
                        .foregroundStyle(.red)
                }
                Button("Find devices") { findDevices() }.disabled(state.busy)
                // A tap on a face picks that device, and sends if a file is chosen.
                Radar(peers: peers, selected: selectedPeer, looking: state.busy) { peer in
                    guard !state.busy else { return }
                    // To a stranger only with the button below, after what is said there.
                    if select(peer) && picked != nil { send() }
                }
                // Known devices first; they proved who they are to this search.
                ForEach(peers.sorted { ($0.name != nil) && ($1.name == nil) }, id: \.address) { peer in
                    let title = label(for: peer)
                    Button(selectedPeer == peer.address ? "Selected: \(title)" : title) { select(peer) }
                        .disabled(state.busy)
                }
                ActionButton("Send", state: state) { send() }.disabled(state.busy || picked == nil || selectedPeer == nil)
            }
            Section("Receive") {
                Toggle("Only from my devices and contacts", isOn: $knownOnly)
                if !knownOnly {
                    Text("Any device on this network can send you a file. Compare the fingerprint afterwards.")
                        .font(.footnote)
                        .foregroundStyle(.red)
                }
                Button("Receive from a nearby device") { receive() }.disabled(state.busy)
                if let received {
                    ShareLink(item: received) { Label("Save or share \(received.lastPathComponent)", systemImage: "square.and.arrow.up") }
                }
            }
            if let peer = unknownPeer {
                Section("Save this device as a contact?") {
                    Text("Fingerprint: \(peer.peerFingerprint)").font(.footnote)
                    Text("Check it matches the fingerprint on the other device's People tab.").font(.footnote)
                    TextField("Name", text: $peerName).textInputAutocapitalization(.words)
                    Button("Fingerprints match — save") { savePeer(peer) }
                        .disabled(state.busy || peerName.trimmingCharacters(in: .whitespaces).isEmpty)
                    Button("Not now") { unknownPeer = nil }
                }
            }
            Section { StatusLine(state: state) }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result { picked = url }
        }
        .task {
            do {
                let (account, loaded) = try await sharely.call { client -> (Bool, [ContactInfo]) in
                    (try client.ownAccount() != nil, try client.listContacts())
                }
                hasAccount = account
                contacts = loaded
                if account {
                    target = .own
                } else if let first = loaded.first {
                    target = .contact(first.contactId)
                }
            } catch {
                state.show(describe(error), error: true)
            }
        }
    }

    private func findDevices() {
        state.perform("Searching the local network…") {
            peers = try await sharely.call { try $0.discoverPeers(timeoutMs: 750) }
            selectedPeer = nil
            if peers.isEmpty { return "No devices found. On the other device, tap Receive and keep Sharely open." }
            let named = peers.filter { $0.name != nil }.count
            return "Found \(peers.count) device(s), \(named) of them yours or a contact's. Choose one above."
        }
    }

    private func label(for peer: PeerInfo) -> String {
        guard let name = peer.name else { return "Unknown device · \(peer.address)" }
        return peer.isOwnDevice ? "\(name) (my device)" : name
    }

    /// Choose a found device, and send to whoever it proved to be. False for a stranger.
    @discardableResult
    private func select(_ peer: PeerInfo) -> Bool {
        selectedPeer = peer.address
        if peer.isOwnDevice && hasAccount {
            target = .own
        } else if let contactId = peer.contactId, contacts.contains(where: { $0.contactId == contactId }) {
            target = .contact(contactId)
        } else {
            return false
        }
        return true
    }

    private func outcome(_ summary: ShareSummary, _ verb: String, checked: Bool) -> String {
        if !checked && summary.peerContactName == nil {
            unknownPeer = summary
            peerName = ""
        }
        let who = summary.peerContactName ?? "the other device"
        return "\(verb) \(summary.chunkCount) chunks (\(who)).\nFingerprint: \(summary.peerFingerprint)"
    }

    private func send() {
        guard let url = picked, let address = selectedPeer else { return }
        let to = target
        state.perform("Sending to \(address)…") {
            let summary = try await sharely.call { client -> ShareSummary in
                let source = try Sharely.copyPicked(url)
                defer { try? FileManager.default.removeItem(at: source.deletingLastPathComponent()) }
                let shareId = randomBytes(16)
                switch to {
                case .own:
                    return try client.sendFileToOwnDevice(
                        sourcePath: source.path, chunkSize: chunkSize, shareId: shareId, peerAddress: address
                    )
                case .contact(let contactId):
                    return try client.sendFileToContact(
                        sourcePath: source.path, chunkSize: chunkSize, shareId: shareId, peerAddress: address,
                        contactId: contactId
                    )
                case .anyone:
                    return try client.sendFile(
                        sourcePath: source.path, chunkSize: chunkSize, shareId: shareId, peerAddress: address
                    )
                }
            }
            if SharedFolder.holds(url) {
                picked = nil
                SharedFiles.shared.sent(url)
            }
            return outcome(summary, "Sent", checked: to != .anyone)
        }
    }

    private func receive() {
        let checked = knownOnly
        state.perform("Waiting for a sender on the local network…") {
            let directory = Sharely.directory("received")
            let watch = state.watchTransfer("Receiving")
            let summary = try await sharely.call { client -> ShareSummary in
                if checked {
                    return try client.receiveFileFromKnownDevices(
                        outputDirectory: directory.path, deviceId: randomBytes(16), watch: watch
                    )
                }
                return try client.receiveFile(outputDirectory: directory.path, deviceId: randomBytes(16), watch: watch)
            }
            received = URL(fileURLWithPath: summary.path)
            return outcome(summary, "Received", checked: checked)
        }
    }

    private func savePeer(_ peer: ShareSummary) {
        let name = peerName.trimmingCharacters(in: .whitespacesAndNewlines)
        state.perform("Saving…") {
            let contact = try await sharely.call {
                try $0.savePeerAsContact(deviceId: peer.peerDeviceId, name: name, verified: true)
            }
            contacts = try await sharely.call { try $0.listContacts() }
            unknownPeer = nil
            return "Saved \(contact.name) as a verified contact."
        }
    }
}
