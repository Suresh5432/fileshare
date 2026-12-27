import SwiftUI

/// What this device sent and received, newest first. Kept only on this device.
struct HistoryView: View {
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @State private var transfers: [TransferRecord] = []
    @State private var clearing = false

    var body: some View {
        GlassForm {
            Text("What this device sent and received. Kept only on this device.").font(.footnote)
            if transfers.isEmpty { Text("Nothing sent or received yet.").font(.footnote) }
            ForEach(transfers, id: \.id) { transfer in
                TransferRow(transfer: transfer)
                    .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                        Button(role: .destructive) { forget(transfer) } label: {
                            Label("Forget", systemImage: "trash")
                        }
                    }
            }
            Section { StatusLine(state: state) }
        }
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("Clear") { clearing = true }.disabled(transfers.isEmpty || state.busy)
            }
        }
        .refreshable { await reload() }
        .onAppear { Task { await reload() } }
        .confirmationDialog("Clear the history?", isPresented: $clearing, titleVisibility: .visible) {
            Button("Clear history", role: .destructive) { clear() }
        } message: {
            Text("Files you received stay where they are.")
        }
    }

    private func reload() async {
        do {
            transfers = try await sharely.call { try $0.transferHistory(limit: 200) }
        } catch {
            state.show(describe(error), error: true)
        }
    }

    private func forget(_ transfer: TransferRecord) {
        state.perform("Forgetting…") {
            _ = try await sharely.call { try $0.deleteTransfer(id: transfer.id) }
            withAnimation { transfers.removeAll { $0.id == transfer.id } }
            return nil
        }
    }

    private func clear() {
        state.perform("Clearing…") {
            try await sharely.call { try $0.clearTransferHistory() }
            transfers = []
            return "History cleared."
        }
    }
}

private struct TransferRow: View {
    let transfer: TransferRecord

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: transfer.direction == .sent ? "arrow.up.circle" : "arrow.down.circle")
                .foregroundStyle(transfer.succeeded ? Color.sharely : Color.red)
            VStack(alignment: .leading, spacing: 2) {
                Text(transfer.fileName.isEmpty ? "Unknown file" : transfer.fileName).lineLimit(1)
                Text(summary).font(.caption).foregroundStyle(.secondary)
                if !transfer.succeeded {
                    Text("Failed: \(transfer.error ?? "unknown error")").font(.caption).foregroundStyle(.red)
                }
            }
            Spacer()
            if let saved {
                ShareLink(item: saved) { Image(systemName: "square.and.arrow.up") }
                    .buttonStyle(.borderless)
                    .accessibilityLabel("Save or share \(saved.lastPathComponent)")
            }
        }
    }

    /// A received file that is still where it was saved.
    private var saved: URL? {
        guard transfer.direction == .received, transfer.succeeded, let path = transfer.path,
              FileManager.default.fileExists(atPath: path) else { return nil }
        return URL(fileURLWithPath: path)
    }

    /// "Sent to Bob · mailbox · 1.2 MB · 5 minutes ago".
    private var summary: String {
        let who = transfer.peerName ?? (transfer.route == .link ? "a link" : "a device")
        let direction = transfer.direction == .sent ? "Sent to" : "Received from"
        let route: String
        switch transfer.route {
        case .nearby: route = "nearby"
        case .internet: route = "internet"
        case .mailbox: route = "mailbox"
        case .link: route = "link"
        }
        let size = transfer.sizeBytes > 0 ? " · \(formatBytes(transfer.sizeBytes))" : ""
        let when = Date(timeIntervalSince1970: TimeInterval(transfer.atUnix))
            .formatted(.relative(presentation: .named))
        return "\(direction) \(who) · \(route)\(size) · \(when)"
    }
}
