import SwiftUI

/// Direct transfer to a device on the same network, without the server.
struct NearbyView: View {
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @State private var picking = false
    @State private var picked: URL?
    @State private var peers: [PeerInfo] = []
    @State private var selectedPeer: String?
    @State private var received: URL?

    var body: some View {
        Form {
            Section("Send to a nearby device") {
                Button("Choose file") { picking = true }.disabled(state.busy)
                if let picked { Text(picked.lastPathComponent).font(.footnote) }
                Button("Find devices") { findDevices() }.disabled(state.busy)
                ForEach(peers, id: \.address) { peer in
                    Button(selectedPeer == peer.address ? "Selected: \(peer.address)" : peer.address) {
                        selectedPeer = peer.address
                    }
                    .disabled(state.busy)
                }
                Button("Send") { send() }.disabled(state.busy || picked == nil || selectedPeer == nil)
            }
            Section("Receive") {
                Button("Receive from a nearby device") { receive() }.disabled(state.busy)
                if let received {
                    ShareLink(item: received) { Label("Save or share the received file", systemImage: "square.and.arrow.up") }
                }
            }
            Section { StatusLine(state: state) }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result { picked = url }
        }
    }

    private func findDevices() {
        state.perform("Searching the local network…") {
            peers = try await sharely.call { try $0.discoverPeers(timeoutMs: 750) }
            selectedPeer = nil
            return peers.isEmpty
                ? "No devices found. On the other device, tap Receive and keep Sharely open."
                : "Choose a device above."
        }
    }

    private func send() {
        guard let url = picked, let address = selectedPeer else { return }
        state.perform("Sending to \(address)…") {
            let summary = try await sharely.call { client -> ShareSummary in
                let source = try Sharely.copyPicked(url)
                defer { try? FileManager.default.removeItem(at: source.deletingLastPathComponent()) }
                return try client.sendFile(
                    sourcePath: source.path,
                    chunkSize: chunkSize,
                    shareId: randomBytes(16),
                    peerAddress: address
                )
            }
            return "Sent \(summary.chunkCount) chunks.\nReceiver fingerprint: \(summary.peerFingerprint)"
        }
    }

    private func receive() {
        state.perform("Waiting for a sender on the local network…") {
            let directory = Sharely.directory("received")
            let summary = try await sharely.call {
                try $0.receiveFile(outputDirectory: directory.path, deviceId: randomBytes(16))
            }
            received = directory.appendingPathComponent("share-\(summary.shareId.hex)")
            return "Received \(summary.chunkCount) chunks.\nSender fingerprint: \(summary.peerFingerprint)"
        }
    }
}
