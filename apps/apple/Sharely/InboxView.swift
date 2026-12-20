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

    var body: some View {
        Form {
            Section("Send") {
                Button("Choose file") { picking = true }.disabled(state.busy)
                if let picked { Text(picked.lastPathComponent).font(.footnote) }
                ActionButton("Send to my other devices", state: state) {
                    send(to: "your devices") { client, path in
                        try client.sendToOwnDevicesViaMailbox(sourcePath: path, chunkSize: chunkSize)
                    }
                }
                .disabled(state.busy || picked == nil)
                ForEach(contacts, id: \.contactId) { contact in
                    Button("Send to \(contact.name)") {
                        send(to: contact.name) { client, path in
                            try client.sendToContactViaMailbox(sourcePath: path, chunkSize: chunkSize, contactId: contact.contactId)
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
            if sharely.serverUrl != nil { refresh() }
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

    private func send(to label: String, _ upload: @escaping (SharelyClient, String) throws -> MailboxSendInfo) {
        guard let url = picked else { return }
        state.perform("Encrypting and uploading…") {
            let info = try await sharely.call { client -> MailboxSendInfo in
                let source = try Sharely.copyPicked(url)
                defer { try? FileManager.default.removeItem(at: source.deletingLastPathComponent()) }
                return try upload(client, source.path)
            }
            picked = nil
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
