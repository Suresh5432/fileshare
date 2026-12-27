import SwiftUI

/// Files sent through the server, for when the other device is not nearby.
struct InboxView: View {
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @ObservedObject private var chats = Chats.shared
    @State private var picking = false
    @State private var picked: URL?
    @State private var contacts: [ContactInfo] = []
    @State private var groups: [RecipientGroupInfo] = []
    @State private var inbox: [MailboxEntry] = []
    @State private var received: URL?
    @State private var requests = DirectRequests.waiting
    /// Where a file can go directly: own devices and contacts' devices.
    @State private var devices: [DirectDevice] = []
    /// Mailbox sends still uploading in the background.
    @State private var backgroundSends: [BackgroundSendInfo] = []
    @State private var canceling: BackgroundSendInfo?

    var body: some View {
        GlassForm {
            if !requests.isEmpty {
                Section {
                    ForEach(requests) { request in
                        VStack(alignment: .leading, spacing: 4) {
                            Text("\(request.name) wants to send you a file").bold()
                            HStack(spacing: 24) {
                                Button("Accept") { accept(request) }
                                Button("Dismiss", role: .cancel) { DirectRequests.remove(request) }
                            }
                            // Otherwise a tap on the row would press both.
                            .buttonStyle(.borderless)
                            .disabled(state.busy)
                        }
                    }
                } header: {
                    Text("Waiting for your yes")
                } footer: {
                    Text("It comes straight from that device over the internet. Keep Sharely open until it has arrived.")
                }
            }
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
                ForEach((chats.list?.people.groups ?? []).filter(\.canWrite), id: \.groupId) { group in
                    Button("Send to group \(group.name)") { send(to: group) }
                        .disabled(state.busy || picked == nil)
                }
                ForEach(groups, id: \.groupId) { group in
                    Button("Send to contact group \(group.name)") {
                        sendInBackground(to: group.name) { client, path, staging in
                            try client.sendToGroupInBackground(
                                sourcePath: path, chunkSize: chunkSize, groupId: group.groupId,
                                stagingDirectory: staging
                            )
                        }
                    }
                    .disabled(state.busy || picked == nil)
                }
            }
            if !devices.isEmpty {
                Section {
                    ForEach(devices) { device in
                        Button("Send to \(device.name)") { sendDirectly(to: device) }
                            .disabled(state.busy || picked == nil)
                    }
                } header: {
                    Text("Send directly over the internet")
                } footer: {
                    Text("Goes straight to one device and is not stored on the server, so it does not count against your plan. The other device has to accept it within \(DirectRequests.senderWaits / 60) minutes; keep Sharely open meanwhile. If the two cannot connect directly, a public relay passes on the encrypted data: it sees both internet addresses, not the file.")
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
            devices = (try? await sharely.call(DirectDevice.all)) ?? []
            groups = (try? await sharely.call { try $0.listRecipientGroups() }) ?? []
            backgroundSends = (try? await sharely.call { try $0.backgroundSends() }) ?? []
            if sharely.serverUrl != nil { refresh() }
        }
        .onReceive(NotificationCenter.default.publisher(for: .mailboxChanged)) { _ in refresh() }
        .onReceive(NotificationCenter.default.publisher(for: .directRequestsChanged)) { _ in
            requests = DirectRequests.waiting
        }
        // Requests go out of date by themselves.
        .task(id: requests.isEmpty) {
            while !requests.isEmpty && !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 10_000_000_000)
                requests = DirectRequests.waiting
            }
        }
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

    /// To everyone in a group of the People tab; it stands in the group's chat too.
    private func send(to group: SharedGroup) {
        guard let url = picked else { return }
        state.perform("Encrypting and sending to \(group.name)…") {
            try await sharely.call { client in
                let source = try Sharely.copyPicked(url)
                defer { try? FileManager.default.removeItem(at: source.deletingLastPathComponent()) }
                try client.sendChatFile(key: "group:\(group.groupId)", sourcePath: source.path, chunkSize: chunkSize)
            }
            picked = nil
            SharedFiles.shared.sent(url)
            return "Sent to \(group.name). It is in the group's chat too."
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

    private func sendDirectly(to device: DirectDevice) {
        guard let url = picked else { return }
        state.perform("Waiting for \(device.name) to accept…") {
            let watch = state.watchTransfer("Sending", cancelled: "Cancelled. Nothing was sent.")
            _ = try await sharely.call { client -> ShareSummary in
                let source = try Sharely.copyPicked(url)
                defer { try? FileManager.default.removeItem(at: source.deletingLastPathComponent()) }
                return try client.sendFileOverInternet(
                    sourcePath: source.path, chunkSize: chunkSize, deviceId: device.deviceId,
                    timeoutSeconds: DirectRequests.senderWaits, watch: watch
                )
            }
            picked = nil
            SharedFiles.shared.sent(url)
            return "Sent to \(device.name)."
        }
    }

    private func accept(_ request: DirectRequest) {
        state.perform("Connecting to \(request.name)…") {
            guard request.isCurrent else {
                DirectRequests.remove(request)
                throw AppError("\(request.name) no longer waits. Ask them to send it again.")
            }
            DirectRequests.remove(request)
            let directory = Sharely.directory("received")
            let watch = state.watchTransfer("Receiving", cancelled: "Cancelled. Ask \(request.name) to send it again if you want it.")
            let summary = try await sharely.call {
                try $0.receiveFileOverInternet(
                    outputDirectory: directory.path, timeoutSeconds: DirectRequests.receiverWaits, watch: watch
                )
            }
            received = URL(fileURLWithPath: summary.path)
            return "Received. Use Save or share to keep it."
        }
    }

    private func receive(_ entry: MailboxEntry) {
        state.perform("Downloading and decrypting…") {
            let directory = Sharely.directory("received")
            let watch = state.watchTransfer("Downloading")
            let summary = try await sharely.call {
                try $0.receiveFromMailbox(shareId: entry.shareId, outputDirectory: directory.path, watch: watch)
            }
            received = URL(fileURLWithPath: summary.path)
            inbox.removeAll { $0.shareId == entry.shareId }
            return "Received. Use Save or share to keep it."
        }
    }
}

/// A device a file can go to directly over the internet.
private struct DirectDevice: Identifiable {
    let deviceId: Data
    let name: String
    var id: Data { deviceId }

    /// This account's other devices and the contacts' devices.
    static func all(_ client: SharelyClient) throws -> [DirectDevice] {
        guard let account = try client.ownAccount() else { return [] }
        let own = account.devices.filter { !$0.isThisDevice }
            .map { DirectDevice(deviceId: $0.deviceId, name: "my \($0.name)") }
        let contacts = try client.listContacts().flatMap { contact in
            contact.devices.filter { !$0.revoked }
                .map { DirectDevice(deviceId: $0.deviceId, name: "\(contact.name) (\($0.name))") }
        }
        return own + contacts
    }
}
