import SwiftUI

/// Files sent through the server, for when the other device is not nearby.
struct InboxView: View {
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @State private var picking = false
    @State private var picked: URL?
    @State private var contacts: [ContactInfo] = []
    @State private var groups: [RecipientGroupInfo] = []
    @State private var inbox: [MailboxEntry] = []
    @State private var received: URL?
    /// Mailbox sends still uploading in the background.
    @State private var backgroundSends: [BackgroundSendInfo] = []
    @State private var canceling: BackgroundSendInfo?

    var body: some View {
        Form {
            SharedFilesSection(picked: $picked)
            Section("Send") {
                Button("Choose file") { picking = true }.disabled(state.busy)
                if let picked { Text(picked.lastPathComponent).font(.footnote) }
                ActionButton("Send to my other devices", state: state) {
                    sendInBackground(to: "your devices") { client, path, staging in
                        try client.sendToOwnDevicesInBackground(
                            sourcePath: path, chunkSize: chunkSize, stagingDirectory: staging
                        )
                    }
                }
                .disabled(state.busy || picked == nil)
                ForEach(contacts, id: \.contactId) { contact in
                    Button("Send to \(contact.name)") {
                        sendInBackground(to: contact.name) { client, path, staging in
                            try client.sendToContactInBackground(
                                sourcePath: path, chunkSize: chunkSize, contactId: contact.contactId,
                                stagingDirectory: staging
                            )
                        }
                    }
                    .disabled(state.busy || picked == nil)
                }
                ForEach(groups, id: \.groupId) { group in
                    Button("Send to group \(group.name)") {
                        send(to: group.name) { client, path in
                            try client.sendToGroupViaMailbox(sourcePath: path, chunkSize: chunkSize, groupId: group.groupId)
                        }
                    }
                    .disabled(state.busy || picked == nil)
                }
            }
            if !backgroundSends.isEmpty {
                Section("Background uploads") {
                    Button("Resume pending uploads") {
                        state.perform("Resuming uploads…") {
                            _ = try await sharely.call { try $0.resumeBackgroundSends() }
                            backgroundSends = try await sharely.call { try $0.backgroundSends() }
                            return "Pending uploads were queued again."
                        }
                    }
                    .disabled(state.busy)
                    ForEach(backgroundSends, id: \.shareId) { send in
                        VStack(alignment: .leading, spacing: 4) {
                            Text("\(send.uploadedChunks) of \(send.chunkCount) chunks uploaded").bold()
                            ProgressView(value: Double(send.uploadedChunks), total: Double(max(send.chunkCount, 1)))
                            Text("\(formatBytes(send.sizeBytes)) · \(send.recipientDevices) device(s)").font(.footnote)
                            if let error = send.error {
                                Text(error).font(.footnote).foregroundStyle(.red)
                            }
                            HStack(spacing: 24) {
                                Button("Retry") { retryUpload(send) }
                                Button("Cancel upload", role: .destructive) { canceling = send }
                            }
                            // Otherwise a tap on the row would press both.
                            .buttonStyle(.borderless)
                            .disabled(state.busy)
                        }
                    }
                }
            }
            Section("Inbox") {
                Button("Check inbox") { refresh() }.disabled(state.busy)
                ForEach(inbox, id: \.shareId) { entry in
                    VStack(alignment: .leading, spacing: 4) {
                        Text("From \(entry.senderName ?? "an unknown device")").bold()
                        Text(formatBytes(entry.sizeBytes)).font(.footnote)
                        if entry.senderName == nil {
                            Text("Add the sender as a contact before you can receive this.").font(.footnote)
                        } else {
                            Button("Receive") { receive(entry) }.disabled(state.busy)
                        }
                    }
                }
                if let received {
                    ShareLink(item: received) { Label("Save or share \(received.lastPathComponent)", systemImage: "square.and.arrow.up") }
                }
            }
            Section { StatusLine(state: state) }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result { picked = url }
        }
        .task {
            contacts = (try? await sharely.call { try $0.listContacts() }) ?? []
            groups = (try? await sharely.call { try $0.listRecipientGroups() }) ?? []
            backgroundSends = (try? await sharely.call { try $0.backgroundSends() }) ?? []
            if sharely.serverUrl != nil { refresh() }
        }
        .onReceive(NotificationCenter.default.publisher(for: .mailboxChanged)) { _ in refresh() }
        // Follow uploads while any are running.
        .task(id: backgroundSends.isEmpty) {
            while !backgroundSends.isEmpty && !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
                if let sends = try? await sharely.call({ try $0.backgroundSends() }) { backgroundSends = sends }
            }
        }
        .confirmationDialog(
            "Cancel upload?",
            isPresented: Binding(get: { canceling != nil }, set: { if !$0 { canceling = nil } }),
            titleVisibility: .visible,
            presenting: canceling
        ) { send in
            Button("Cancel upload", role: .destructive) { cancelUpload(send) }
        } message: { _ in
            Text("Sharely will withdraw this mailbox share and remove its staged chunks. Recipients will not be able to receive it.")
        }
    }

    private func refresh() {
        state.perform("Checking the inbox…") {
            // Synced-folder files are fetched from the Folders tab.
            let all = try await sharely.call { try $0.mailboxInbox() }
            inbox = all.filter { $0.folderTitle == nil }
            let forFolders = all.count - inbox.count
            if !inbox.isEmpty { return nil }
            return forFolders > 0 ? "Nothing waiting here. \(forFolders) folder file(s) can be opened from Folders." : "Nothing waiting."
        }
    }

    /// Encrypt the picked file into staged chunks and hand them to the
    /// background uploader, which carries on while the app is suspended.
    private func sendInBackground(
        to label: String,
        _ upload: @escaping (SharelyClient, String, String) throws -> BackgroundSendInfo
    ) {
        guard let url = picked else { return }
        state.perform("Encrypting and queueing for \(label)…") {
            let staging = Sharely.directory("mailbox-staging")
            let info = try await sharely.call { client -> BackgroundSendInfo in
                let source = try Sharely.copyPicked(url)
                defer { try? FileManager.default.removeItem(at: source.deletingLastPathComponent()) }
                return try upload(client, source.path, staging.path)
            }
            picked = nil
            SharedFiles.shared.sent(url)
            backgroundSends = try await sharely.call { try $0.backgroundSends() }
            return "Queued \(formatBytes(info.sizeBytes)) for \(label) (\(info.recipientDevices) device(s)). Upload continues in the background."
        }
    }

    /// Only what the server does not have yet is sent again.
    private func retryUpload(_ send: BackgroundSendInfo) {
        state.perform("Retrying the upload…") {
            let retried = try await sharely.call { try $0.retryBackgroundSend(shareId: send.shareId) }
            backgroundSends = try await sharely.call { try $0.backgroundSends() }
            return "Queued again: \(retried.uploadedChunks) of \(retried.chunkCount) chunks were already uploaded."
        }
    }

    private func cancelUpload(_ send: BackgroundSendInfo) {
        canceling = nil
        state.perform("Cancelling upload…") {
            try await sharely.call { try $0.cancelBackgroundSend(shareId: send.shareId) }
            BackgroundUploads.shared.cancel(shareId: send.shareId)
            backgroundSends = try await sharely.call { try $0.backgroundSends() }
            return "Upload cancelled."
        }
    }

    private func send(to label: String, _ upload: @escaping (SharelyClient, String) throws -> MailboxSendInfo) {
        guard let url = picked else { return }
        state.perform("Encrypting and uploading…") {
            let info = try await sharely.call { client -> MailboxSendInfo in
                let source = try Sharely.copyPicked(url)
                defer { try? FileManager.default.removeItem(at: source.deletingLastPathComponent()) }
                return try upload(client, source.path)
            }
            picked = nil
            SharedFiles.shared.sent(url)
            return "Sent \(formatBytes(info.sizeBytes)) to \(label) (\(info.recipientDevices) device(s))."
        }
    }

    private func receive(_ entry: MailboxEntry) {
        state.perform("Downloading and decrypting…") {
            let directory = Sharely.directory("received")
            let watch = state.watchReceive("Downloading")
            let summary = try await sharely.call {
                try $0.receiveFromMailbox(shareId: entry.shareId, outputDirectory: directory.path, watch: watch)
            }
            received = URL(fileURLWithPath: summary.path)
            inbox.removeAll { $0.shareId == entry.shareId }
            return "Received. Use Save or share to keep it."
        }
    }
}
