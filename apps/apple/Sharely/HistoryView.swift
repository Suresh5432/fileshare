import SwiftUI

/// What this device sent and received, newest first. Kept only on this device.
struct HistoryView: View {
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @State private var transfers: [TransferRecord] = []
    @State private var clearing = false
    /// Nil for all.
    @State private var only: TransferDirection?
    /// Files on their way to the server while the user does something else.
    @State private var uploads: [BackgroundSendInfo] = []
    @State private var canceling: BackgroundSendInfo?

    private var listed: [TransferRecord] { transfers.filter { only == nil || $0.direction == only } }

    var body: some View {
        CardForm {
            Section {
                Picker("Show", selection: $only) {
                    Text("All").tag(TransferDirection?.none)
                    Text("Sent").tag(TransferDirection?.some(.sent))
                    Text("Received").tag(TransferDirection?.some(.received))
                }
                .pickerStyle(.segmented)
            }
            if !uploads.isEmpty { uploading }
            Section {
                if listed.isEmpty { Text("Nothing here yet.").foregroundStyle(.secondary) }
                ForEach(listed, id: \.id) { transfer in
                    TransferRow(transfer: transfer, saves: true)
                        .listRowInsets(EdgeInsets())
                        .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                            Button(role: .destructive) { forget(transfer) } label: {
                                Label("Forget", systemImage: "trash")
                            }
                        }
                }
            } footer: {
                Text("This list is kept only on this phone. Received files stay private to Sharely until you save them.")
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
        .task(id: uploads.isEmpty) {
            while !uploads.isEmpty && !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
                if let now = try? await sharely.call({ try $0.backgroundSends() }) { uploads = now }
            }
        }
        .confirmationDialog("Cancel this upload?", isPresented: shown($canceling), titleVisibility: .visible, presenting: canceling) { send in
            Button("Cancel upload", role: .destructive) { cancel(send) }
        } message: { _ in
            Text("Nobody gets that file then.")
        }
        .confirmationDialog("Clear the history?", isPresented: $clearing, titleVisibility: .visible) {
            Button("Clear history", role: .destructive) { clear() }
        } message: {
            Text("Files you received stay where they are.")
        }
    }

    private var uploading: some View {
        Section("Uploading") {
            ForEach(uploads, id: \.shareId) { send in
                CardRow(
                    title: "\(formatBytes(send.sizeBytes)) for \(send.recipientDevices) \(send.recipientDevices == 1 ? "device" : "devices")",
                    detail: send.error ?? "Goes on when you leave the app", isError: send.error != nil,
                    progress: Double(send.uploadedChunks) / Double(max(send.chunkCount, 1))
                ) { KindBadge(kind: .files) } end: {
                    HStack(spacing: 14) {
                        Button { retry(send) } label: { Image(systemName: "arrow.clockwise") }.accessibilityLabel("Try again")
                        Button { canceling = send } label: { Image(systemName: "xmark") }.accessibilityLabel("Cancel this upload")
                    }
                    // Otherwise a tap on the row would press both.
                    .buttonStyle(.borderless)
                    .disabled(state.busy)
                }
                .listRowInsets(EdgeInsets())
            }
        }
    }

    /// Only what the server does not have yet is sent again.
    private func retry(_ send: BackgroundSendInfo) {
        state.perform("Trying again…") {
            _ = try await sharely.call { try $0.retryBackgroundSend(shareId: send.shareId) }
            uploads = try await sharely.call { try $0.backgroundSends() }
            return nil
        }
    }

    private func cancel(_ send: BackgroundSendInfo) {
        state.perform("Cancelling…") {
            try await sharely.call { try $0.cancelBackgroundSend(shareId: send.shareId) }
            BackgroundUploads.shared.cancel(shareId: send.shareId)
            uploads = try await sharely.call { try $0.backgroundSends() }
            return "Cancelled. Nobody gets that file."
        }
    }

    private func reload() async {
        do {
            transfers = try await sharely.call { try $0.transferHistory(limit: 200) }
            uploads = try await sharely.call { try $0.backgroundSends() }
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

/// One line of the history.
struct TransferRow: View {
    let transfer: TransferRecord
    /// Whether it offers the file itself.
    var saves = false

    private var sent: Bool { transfer.direction == .sent }
    private var name: String { transfer.fileName.isEmpty ? "Unknown file" : transfer.fileName }

    var body: some View {
        CardRow(
            title: name,
            detail: transfer.succeeded ? (gone ? "No longer in the app · " : "") + summary : "\(sent ? "Not sent" : "Not received"): \(transfer.error ?? "unknown error")",
            isError: !transfer.succeeded
        ) { KindBadge(kind: Kind.of(name: name)) } end: {
            if saves, let saved {
                ShareLink(item: saved) { Image(systemName: "square.and.arrow.up") }
                    .buttonStyle(.borderless)
                    .accessibilityLabel("Save or share \(saved.lastPathComponent)")
            } else if transfer.succeeded {
                Image(systemName: sent ? "arrow.up" : "arrow.down").foregroundStyle(.secondary).accessibilityHidden(true)
            }
        }
    }

    /// The list remembers a received file that is not there any more.
    private var gone: Bool { !sent && transfer.succeeded && transfer.path != nil && saved == nil }

    /// A received file that is still where it was saved.
    private var saved: URL? {
        guard transfer.direction == .received, transfer.succeeded, let path = transfer.path,
              FileManager.default.fileExists(atPath: path) else { return nil }
        return URL(fileURLWithPath: path)
    }

    /// "To Bob · 1.2 MB · 5 minutes ago".
    private var summary: String {
        let who = transfer.peerName ?? (transfer.route == .link ? "a link" : "a device")
        let size = transfer.sizeBytes > 0 ? " · \(formatBytes(transfer.sizeBytes))" : ""
        let when = Date(timeIntervalSince1970: TimeInterval(transfer.atUnix)).formatted(.relative(presentation: .named))
        return "\(sent ? "To" : "From") \(who)\(size) · \(when)"
    }
}
