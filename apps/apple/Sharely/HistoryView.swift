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
    /// Holding a file starts choosing several, to save or delete together.
    @State private var chosen = Set<Int64>()
    @State private var deleting = false

    private var choosing: Bool { !chosen.isEmpty }
    private var picked: [TransferRecord] { transfers.filter { chosen.contains($0.id) } }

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
                NavigationLink("From all your devices") { AccountHistoryView().navigationTitle("All devices") }
            }
            // Above the list, which can be long.
            if state.busy || state.message != nil { Section { StatusLine(state: state) } }
            if !uploads.isEmpty { uploading }
            Section {
                if listed.isEmpty { Text("Nothing here yet.").foregroundStyle(.secondary) }
                ForEach(listed, id: \.id) { transfer in
                    HStack(spacing: 0) {
                        if choosing {
                            Image(systemName: chosen.contains(transfer.id) ? "checkmark.circle.fill" : "circle")
                                .font(.title3)
                                .foregroundStyle(chosen.contains(transfer.id) ? Color.button : Color.secondary)
                                .padding(.leading, 14)
                                .accessibilityLabel(chosen.contains(transfer.id) ? "Selected" : "Not selected")
                        }
                        TransferRow(transfer: transfer, saves: !choosing)
                    }
                        .contentShape(Rectangle())
                        .onTapGesture { if choosing { toggle(transfer) } }
                        .onLongPressGesture { toggle(transfer) }
                        .listRowInsets(EdgeInsets())
                        .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                            Button(role: .destructive) { forget(transfer) } label: {
                                Label("Forget", systemImage: "trash")
                            }
                        }
                }
            } footer: {
                Text("Hold a file to select several. This list is kept only on this phone.")
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                if choosing {
                    Button("Save") { saveChosen() }.disabled(state.busy || !picked.contains { Self.kept($0) != nil })
                    Button("Delete", role: .destructive) { deleting = true }.disabled(state.busy)
                } else {
                    Button("Clear") { clearing = true }.disabled(transfers.isEmpty || state.busy)
                }
            }
            ToolbarItemGroup(placement: .bottomBar) {
                if choosing {
                    Button(listed.allSatisfy { chosen.contains($0.id) } ? "Select none" : "Select all") {
                        chosen = listed.allSatisfy { chosen.contains($0.id) } ? [] : Set(listed.map(\.id))
                    }
                    Spacer()
                    Text("\(chosen.count) selected").font(.subheadline)
                    Spacer()
                    Button("Done") { chosen = [] }
                }
            }
        }
        .confirmationDialog(chosen.count == 1 ? "Delete this file?" : "Delete \(chosen.count) files?", isPresented: $deleting, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { deleteChosen() }
        } message: {
            Text("They leave this list, and Sharely's own copies of received files are deleted. Copies in the Files app and the files you sent stay.")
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
            await Met.shared.look(transfers.filter { $0.peerName == nil }.map(\.peerDeviceId))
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

    /// A received file that is still where the app keeps it.
    private static func kept(_ transfer: TransferRecord) -> String? {
        guard transfer.direction == .received, transfer.succeeded, let path = transfer.path,
              FileManager.default.fileExists(atPath: path) else { return nil }
        return path
    }

    private func toggle(_ transfer: TransferRecord) {
        if chosen.contains(transfer.id) { chosen.remove(transfer.id) } else { chosen.insert(transfer.id) }
    }

    /// Copies of the chosen files in the Files app, in the folder Sharely.
    private func saveChosen() {
        let paths = picked.compactMap(Self.kept)
        chosen = []
        state.perform("Saving…") {
            let saved = paths.filter { Sharely.showInFiles($0) }.count
            if saved < paths.count {
                throw AppError("\(saved) of \(paths.count) saved. The others could not be copied.")
            }
            return saved == 1 ? "Saved in the Files app, in the folder Sharely." : "\(saved) files saved in the Files app, in the folder Sharely."
        }
    }

    private func deleteChosen() {
        let gone = picked
        chosen = []
        state.perform("Deleting…") {
            try await sharely.call { client -> Void in
                for one in gone {
                    _ = try client.deleteTransfer(id: one.id)
                    if let path = Self.kept(one) { try? FileManager.default.removeItem(atPath: path) }
                }
            }
            let ids = Set(gone.map(\.id))
            withAnimation { transfers.removeAll { ids.contains($0.id) } }
            return gone.count == 1 ? "Deleted." : "\(gone.count) deleted."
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

/// What all devices of the account sent and received. The server knows no names.
struct AccountHistoryView: View {
    @StateObject private var state = ActionState()
    @State private var transfers: [AccountTransfer]?
    @State private var more = false

    var body: some View {
        CardForm {
            Section {
                if transfers?.isEmpty == true { Text("Nothing here yet.").foregroundStyle(.secondary) }
                ForEach(transfers ?? [], id: \.id) { one in
                    CardRow(title: title(one), detail: when(one)) {
                        Badge(symbol: one.direction == "sent" ? "arrow.up" : "arrow.down", back: Color(hex: 0xDFF5E8), ink: Color(hex: 0x0B6B38))
                    } end: { EmptyView() }
                    .listRowInsets(EdgeInsets())
                }
                if more { Button("Show older") { load(after: transfers?.last?.id) }.disabled(state.busy) }
                StatusLine(state: state)
            } footer: {
                Text("From every device and browser of your account. Your server knows only the size and time, not the file or who it went to.")
            }
        }
        .onAppear { if transfers == nil { load(after: nil) } }
    }

    private func title(_ one: AccountTransfer) -> String {
        "\(formatBytes(one.sizeBytes)) \(one.direction == "sent" ? "sent" : "received")"
    }

    private func when(_ one: AccountTransfer) -> String {
        let seconds = max(1, one.durationMs / 1000)
        let took = seconds < 60 ? "\(seconds) s" : "\(seconds / 60) min"
        let date = Date(timeIntervalSince1970: TimeInterval(one.finishedAt))
        return "in \(took) · \(date.formatted(.relative(presentation: .named)))"
    }

    private func load(after last: Int64?) {
        state.perform("Loading…") {
            let page = try await Sharely.shared.call { try $0.accountHistory(before: last) }
            transfers = (last == nil ? [] : transfers ?? []) + page.transfers
            more = page.more
            return nil
        }
    }
}

/// One line of the history.
struct TransferRow: View {
    let transfer: TransferRecord
    /// Whether it offers the file itself.
    var saves = false
    @ObservedObject private var met = Met.shared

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
        let who = transfer.peerName ?? met.people[transfer.peerDeviceId.hex]?.name ?? (transfer.route == .link ? "a link" : "a device")
        let size = transfer.sizeBytes > 0 ? " · \(formatBytes(transfer.sizeBytes))" : ""
        let when = Date(timeIntervalSince1970: TimeInterval(transfer.atUnix)).formatted(.relative(presentation: .named))
        return "\(sent ? "To" : "From") \(who)\(size) · \(when)"
    }
}
