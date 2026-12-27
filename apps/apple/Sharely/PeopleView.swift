import SwiftUI

/// Friends, requests and groups.
struct PeopleView: View {
    @StateObject private var state = ActionState()

    var body: some View {
        CardForm {
            FriendsSections(state: state) { Navigator.shared.openChat($0) }
            Section {
                NavigationLink("My code and contacts", value: Place.contacts)
            } footer: {
                Text("Add people with a QR code, no account needed.")
            }
            Section { StatusLine(state: state) }
        }
        .toolbar { ToolbarItem(placement: .navigationBarTrailing) { ScanButton() } }
    }
}

/// Contacts (other people's accounts or single devices) and recipient groups.
struct ContactsView: View {
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @State private var accountId: String?
    @State private var deviceKey = ""
    @State private var fingerprint = ""
    @State private var contacts: [ContactInfo] = []
    @State private var groups: [RecipientGroupInfo] = []

    /// Someone's code from the Scan button.
    @State private var scannedCode: String?
    @State private var newName = ""
    @State private var newCode = ""
    @State private var newVerified = false

    @State private var groupName = ""
    @State private var groupMembers: Set<Data> = []

    @State private var renaming: ContactInfo?
    @State private var renameText = ""
    @State private var removing: ContactInfo?
    @State private var deletingGroup: RecipientGroupInfo?
    @State private var scanningNew = false
    @State private var verifying: ContactInfo?
    @State private var scanningVerify = false

    var body: some View {
        CardForm {
            if let code = scannedCode {
                Section("Code scanned") {
                    Text("Whose is it? Give the person a name to save them.")
                    TextField("Name", text: $newName).textInputAutocapitalization(.words)
                    Button("Save contact") {
                        scannedCode = nil
                        addFromQr(code)
                    }
                    .disabled(state.busy || newName.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            Section {
                Text("Let the other person scan this on their People tab, under My code and contacts:")
                QrImage(text: accountId ?? deviceKey)
                if let accountId {
                    Text("Account ID — give this to people who want to send to all your devices:")
                    Text(accountId).font(.footnote.monospaced()).textSelection(.enabled)
                    Button("Copy account ID") { UIPasteboard.general.string = accountId }
                    ShareLink(item: accountId) { Label("Share account ID", systemImage: "square.and.arrow.up") }
                } else {
                    Text("Create or join an account under Me to get an account ID. Until then, share this device's key.")
                }
                Text("This device's key:")
                Text(deviceKey).font(.footnote.monospaced()).textSelection(.enabled)
                Button("Copy device key") { UIPasteboard.general.string = deviceKey }
                Text("Fingerprint: \(fingerprint)").font(.footnote)
            } header: {
                Text("Your details")
            }

            Section("Add a contact") {
                TextField("Name", text: $newName).textInputAutocapitalization(.words)
                if canScanQrCodes {
                    Button("Scan their QR code") { scanningNew = true }
                        .disabled(state.busy || newName.trimmingCharacters(in: .whitespaces).isEmpty)
                    Text("Or paste their code:").font(.footnote)
                }
                TextField("Their account ID or device key", text: $newCode, axis: .vertical)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                Toggle("I got this from them directly, or compared the fingerprint with their screen", isOn: $newVerified)
                Button("Add contact") { addContact() }
                    .disabled(state.busy || newName.trimmingCharacters(in: .whitespaces).isEmpty || newCode.isEmpty)
            }

            Section("Contacts") {
                if contacts.isEmpty { Text("No contacts yet.") }
                ForEach(contacts, id: \.contactId) { contact in
                    VStack(alignment: .leading, spacing: 4) {
                        Text(contact.name).bold()
                        Text("\(contact.userId != nil ? "Account" : "Single device") · \(verificationLabel(contact.verification))")
                            .font(.footnote)
                        ForEach(contact.devices, id: \.deviceId) { device in
                            Text("\(device.name): \(device.fingerprint)\(device.revoked ? " (removed)" : "")")
                                .font(.caption.monospaced())
                        }
                        HStack {
                            if contact.verification == "first_use" {
                                Button("Verified") { verify(contact) }
                            }
                            if contact.userId != nil {
                                Button("Refresh") { refresh(contact) }
                            }
                            if contact.verification != "qr" && canScanQrCodes {
                                Button("Verify by QR") {
                                    verifying = contact
                                    scanningVerify = true
                                }
                            }
                            Button("Rename") {
                                renameText = contact.name
                                renaming = contact
                            }
                            Button("Remove", role: .destructive) { removing = contact }
                        }
                        .buttonStyle(.borderless)
                        .disabled(state.busy)
                    }
                }
            }

            Section {
                ForEach(groups, id: \.groupId) { group in
                    VStack(alignment: .leading, spacing: 4) {
                        Text(group.name).bold()
                        Text(memberNames(group)).font(.footnote)
                        Button("Delete", role: .destructive) { deletingGroup = group }
                            .buttonStyle(.borderless)
                            .disabled(state.busy)
                    }
                }
                if contacts.isEmpty {
                    Text("Add contacts to make a group.")
                } else {
                    TextField("New contact group name", text: $groupName)
                    ForEach(contacts, id: \.contactId) { contact in
                        Toggle(contact.name, isOn: Binding(
                            get: { groupMembers.contains(contact.contactId) },
                            set: { on in
                                if on { groupMembers.insert(contact.contactId) } else { groupMembers.remove(contact.contactId) }
                            }
                        ))
                    }
                    Button("Create contact group") { createGroup() }
                        .disabled(state.busy || groupName.trimmingCharacters(in: .whitespaces).isEmpty || groupMembers.isEmpty)
                }
            } header: {
                Text("Contact groups")
            } footer: {
                Text("A group sends to every device of its contacts, including devices they add later.")
            }

            Section { StatusLine(state: state) }
        }
        .task {
            scannedCode = Navigator.shared.scannedCode
            Navigator.shared.scannedCode = nil
            await load()
        }
        .qrScanner(isPresented: $scanningNew) { scanned in addFromQr(scanned) }
        .qrScanner(isPresented: $scanningVerify) { scanned in
            if let contact = verifying { verifyByQr(contact, scanned) }
            verifying = nil
        }
        .alert("Rename contact", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField("Name", text: $renameText)
            Button("Rename") {
                if let contact = renaming { rename(contact, to: renameText) }
            }
            Button("Cancel", role: .cancel) {}
        }
        .confirmationDialog(
            "Remove \(removing?.name ?? "contact")?",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            titleVisibility: .visible
        ) {
            Button("Remove", role: .destructive) {
                if let contact = removing { remove(contact) }
            }
        } message: {
            Text("You will no longer be able to send to or receive from their devices until you add them again.")
        }
        .confirmationDialog(
            "Delete \(deletingGroup?.name ?? "group")?",
            isPresented: Binding(get: { deletingGroup != nil }, set: { if !$0 { deletingGroup = nil } }),
            titleVisibility: .visible
        ) {
            Button("Delete", role: .destructive) {
                if let group = deletingGroup { deleteGroup(group) }
            }
        } message: {
            Text("The contacts in it stay.")
        }
    }

    private func load() async {
        do {
            let device = try await sharely.call { $0.deviceInfo() }
            deviceKey = device.publicKey.hex
            fingerprint = device.fingerprint
            try await reload()
        } catch {
            state.show(describe(error), error: true)
        }
    }

    private func reload() async throws {
        let (loadedContacts, loadedGroups, account) = try await sharely.call { client -> ([ContactInfo], [RecipientGroupInfo], AccountInfo?) in
            (try client.listContacts(), try client.listRecipientGroups(), try client.ownAccount())
        }
        contacts = loadedContacts
        groups = loadedGroups
        accountId = account?.userId.hex
    }

    private func addContact() {
        let name = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        let verified = newVerified
        state.perform("Adding…") {
            guard let bytes = Data(hex: newCode) else { throw AppError("That is not an account ID or device key.") }
            let contact = try await sharely.call { client -> ContactInfo in
                switch bytes.count {
                case 32: return try client.addAccountContact(name: name, userId: bytes, verified: verified)
                case 64: return try client.addContact(name: name, publicKey: bytes, verified: verified)
                default: throw AppError("An account ID has 64 characters and a device key 128.")
                }
            }
            newName = ""
            newCode = ""
            newVerified = false
            try await reload()
            return "Added \(contact.name) (\(contact.devices.count) device(s))."
        }
    }

    private func addFromQr(_ code: String) {
        let name = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        state.perform("Adding…") {
            let contact = try await sharely.call { try $0.addContactFromQr(name: name, code: code) }
            newName = ""
            try await reload()
            return "Added \(contact.name) (\(contact.devices.count) device(s)), verified by QR."
        }
    }

    private func verifyByQr(_ contact: ContactInfo, _ code: String) {
        state.perform("Checking…") {
            _ = try await sharely.call { try $0.verifyContactByQr(contactId: contact.contactId, code: code) }
            try await reload()
            return "\(contact.name) is verified by QR."
        }
    }

    private func verify(_ contact: ContactInfo) {
        state.perform("Saving…") {
            _ = try await sharely.call { try $0.verifyContact(contactId: contact.contactId) }
            try await reload()
            return "\(contact.name) is marked as verified."
        }
    }

    private func refresh(_ contact: ContactInfo) {
        state.perform("Fetching their devices…") {
            let updated = try await sharely.call { try $0.refreshContact(contactId: contact.contactId) }
            try await reload()
            return "\(updated.name) has \(updated.devices.filter { !$0.revoked }.count) device(s)."
        }
    }

    private func rename(_ contact: ContactInfo, to name: String) {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        state.perform("Renaming…") {
            _ = try await sharely.call { try $0.renameContact(contactId: contact.contactId, name: trimmed) }
            try await reload()
            return nil
        }
    }

    private func remove(_ contact: ContactInfo) {
        state.perform("Removing…") {
            _ = try await sharely.call { try $0.removeContact(contactId: contact.contactId) }
            try await reload()
            return "Removed \(contact.name)."
        }
    }

    private func createGroup() {
        let name = groupName.trimmingCharacters(in: .whitespacesAndNewlines)
        let devices = contacts
            .filter { groupMembers.contains($0.contactId) }
            .flatMap { contact in contact.devices.filter { !$0.revoked }.map(\.deviceId) }
        state.perform("Creating…") {
            let group = try await sharely.call { try $0.createRecipientGroup(name: name, deviceIds: devices) }
            groupName = ""
            groupMembers = []
            try await reload()
            return "Created \(group.name). Send to it from Home."
        }
    }

    private func deleteGroup(_ group: RecipientGroupInfo) {
        state.perform("Deleting…") {
            _ = try await sharely.call { try $0.deleteRecipientGroup(groupId: group.groupId) }
            try await reload()
            return "Deleted \(group.name)."
        }
    }

    /// The contacts a group's devices still belong to.
    private func memberNames(_ group: RecipientGroupInfo) -> String {
        let ids = Set(group.deviceIds)
        let names = contacts
            .filter { contact in contact.devices.contains { !$0.revoked && ids.contains($0.deviceId) } }
            .map(\.name)
        return names.isEmpty ? "No current contacts" : names.joined(separator: ", ")
    }
}

func verificationLabel(_ verification: String) -> String {
    switch verification {
    case "first_use": return "not verified"
    case "fingerprint": return "verified"
    case "qr": return "verified by QR"
    default: return verification
    }
}
