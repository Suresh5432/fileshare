import SwiftUI
import Security
import UniformTypeIdentifiers

struct ContentView: View {
    @State private var selectedFileURL: URL?
    @State private var peers: [PeerInfo] = []
    @State private var selectedPeer: PeerInfo?
    @State private var status = "Choose a file to send, or receive a file from a peer."
    @State private var isWorking = false
    @State private var planStatus = "Plan: Free"

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    Text(status)
                        .frame(maxWidth: .infinity, alignment: .leading)

                    fileImporter

                    Button("Choose file") {
                        presentFileImporter = true
                    }
                    .disabled(isWorking)

                    Button("Discover peers") {
                        discoverPeers()
                    }
                    .disabled(isWorking)

                    ForEach(peers, id: \.address) { peer in
                        Button(peer.address == selectedPeer?.address ? "Selected: \(peer.address)" : "Peer: \(peer.address)") {
                            selectedPeer = peer
                            status = "Selected peer \(peer.address)."
                        }
                        .disabled(isWorking)
                    }

                    Button("Send file") {
                        sendFile()
                    }
                    .disabled(isWorking || selectedFileURL == nil || selectedPeer == nil)

                    Button("Receive file") {
                        receiveFile()
                    }
                    .disabled(isWorking)

                    if isWorking {
                        ProgressView()
                    }

                    Button("Plan") {
                        loadPlan()
                    }

                    Text(planStatus)
                        .font(.footnote)
                }
                .buttonStyle(.borderedProminent)
                .padding()
            }
            .navigationTitle("Sharely")
        }
    }

    @State private var presentFileImporter = false

    private var fileImporter: some View {
        FileImporter(
            isPresented: $presentFileImporter,
            allowedContentTypes: [.item],
            allowsMultipleSelection: false
        ) { result in
            if case .success(let urls) = result, let url = urls.first {
                selectedFileURL = url
                status = "File selected. Discover a peer to send it."
            }
        }
    }

    private var databasePath: String {
        let directory = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        excludeFromBackup(directory)
        return directory.appendingPathComponent("sharely.sqlite").path
    }

    private var receivedDirectory: String {
        let directory = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("received", isDirectory: true)
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        excludeFromBackup(directory)
        return directory.path
    }

    private func excludeFromBackup(_ url: URL) {
        var resourceURL = url
        var resourceValues = URLResourceValues()
        resourceValues.isExcludedFromBackup = true
        try? resourceURL.setResourceValues(resourceValues)
    }

    private func discoverPeers() {
        isWorking = true
        status = "Searching the local network..."
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let client = try SharelyClient(databasePath: databasePath)
                let found = try client.discoverPeers(timeoutMs: 750)
                DispatchQueue.main.async {
                    peers = found
                    selectedPeer = nil
                    status = found.isEmpty
                        ? "No peers found. On another device, keep Sharely open to receive."
                        : "Choose a discovered peer below."
                }
            } catch {
                DispatchQueue.main.async {
                    status = "Peer discovery failed: \(error.localizedDescription)"
                }
            }
            DispatchQueue.main.async {
                isWorking = false
            }
        }
    }

    private func sendFile() {
        guard let sourceURL = selectedFileURL, let peer = selectedPeer else { return }
        isWorking = true
        status = "Sending file to \(peer.address)..."
        let needsSecurityScope = sourceURL.startAccessingSecurityScopedResource()
        DispatchQueue.global(qos: .userInitiated).async {
            defer {
                if needsSecurityScope {
                    sourceURL.stopAccessingSecurityScopedResource()
                }
            }
            do {
                var shareId = Data(count: 16)
                _ = shareId.withUnsafeMutableBytes { bytes in
                    SecRandomCopyBytes(kSecRandomDefault, 16, bytes.baseAddress!)
                }
                let client = try SharelyClient(databasePath: databasePath)
                let summary = try client.sendFile(
                    sourcePath: sourceURL.path,
                    chunkSize: 1_048_576,
                    shareId: shareId,
                    peerAddress: peer.address
                )
                DispatchQueue.main.async {
                    status = "Transfer complete: \(summary.chunkCount) chunks.\nReceiver fingerprint: \(summary.peerFingerprint)"
                }
            } catch {
                DispatchQueue.main.async {
                    status = "Could not send file: \(error.localizedDescription)"
                }
            }
            DispatchQueue.main.async {
                isWorking = false
            }
        }
    }

    private func receiveFile() {
        isWorking = true
        status = "Waiting for a sender on the local network..."
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                var deviceId = Data(count: 16)
                _ = deviceId.withUnsafeMutableBytes { bytes in
                    SecRandomCopyBytes(kSecRandomDefault, 16, bytes.baseAddress!)
                }
                let client = try SharelyClient(databasePath: databasePath)
                let summary = try client.receiveFile(outputDirectory: receivedDirectory, deviceId: deviceId)
                DispatchQueue.main.async {
                    status = "Received \(summary.chunkCount) chunks.\nSaved in app-private storage.\nSender fingerprint: \(summary.peerFingerprint)"
                }
            } catch {
                DispatchQueue.main.async {
                    status = "Could not receive file: \(error.localizedDescription)"
                }
            }
            DispatchQueue.main.async {
                isWorking = false
            }
        }
    }

    private func loadPlan() {
        do {
            let client = try SharelyClient(databasePath: databasePath)
            if let entitlement = try client.getEntitlement(accountId: deviceAccountId()) {
                planStatus = "Plan: \(entitlement.planId)\nMailbox: \(entitlement.mailboxQuotaBytes / 1_073_741_824) GB"
            } else {
                planStatus = "Plan: Free\nMailbox: 5 GB"
            }
        } catch {
            planStatus = "Could not load plan: \(error.localizedDescription)"
        }
    }

    private func deviceAccountId() -> String {
        let key = "sharely.account-id"
        if let accountId = UserDefaults.standard.string(forKey: key) {
            return accountId
        }
        let accountId = UUID().uuidString
        UserDefaults.standard.set(accountId, forKey: key)
        return accountId
    }
}
