import SwiftUI
import UIKit

struct AccountView: View {
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @State private var serverUrl = Sharely.shared.serverUrl ?? ""
    @State private var account: AccountInfo?
    @State private var fingerprint = ""
    @State private var plan: String?
    @State private var joinUserId = ""
    @State private var joinRequest: String?
    @State private var approveText = ""
    @State private var pending: JoinRequestInfo?
    @State private var removing: AccountDeviceInfo?
    @State private var deleting = false

    var body: some View {
        Form {
            Section("Server") {
                TextField("https://sharely.example.org", text: $serverUrl)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .keyboardType(.URL)
                Button("Save server") {
                    state.perform("Checking the address…") {
                        try await sharely.connect(serverUrl)
                        return "Server saved."
                    }
                }
                .disabled(state.busy || serverUrl.isEmpty)
                Text("This device's fingerprint: \(fingerprint)").font(.footnote)
            }

            if let account {
                accountSections(account)
            } else {
                startSections
            }

            Section { StatusLine(state: state) }
        }
        .task {
            do {
                let (device, own) = try await sharely.call { ($0.deviceInfo().fingerprint, try $0.ownAccount()) }
                fingerprint = device
                account = own
            } catch {
                state.show(describe(error), error: true)
            }
        }
        .confirmationDialog(
            "Remove \(removing?.name ?? "device")?",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            titleVisibility: .visible
        ) {
            Button("Remove", role: .destructive) {
                guard let device = removing else { return }
                state.perform("Removing the device…") {
                    account = try await sharely.call { try $0.revokeDevice(deviceId: device.deviceId) }
                    _ = try await sharely.call { try $0.syncDocuments(waitSeconds: 0) }
                    return "\(device.name) was removed."
                }
            }
        } message: {
            Text("It will no longer be able to sign in or receive anything sent after this. Files it already has stay on it.")
        }
        .alert("Delete your account?", isPresented: $deleting) {
            Button("Delete account", role: .destructive) {
                state.perform("Deleting the account…") {
                    try await sharely.call { try $0.deleteAccount() }
                    account = nil
                    plan = nil
                    return "Your account was deleted."
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This removes the account and all its devices, shares, links, clipboard, synced documents and plan from the server. It cannot be undone, and your other devices will be signed out. A subscription bought in the App Store must be cancelled there.")
        }
    }

    @ViewBuilder
    private var startSections: some View {
        Section("Start") {
            Text("Create a new account with this device, or add this device to an account you already use.")
            Button("Create account") {
                state.perform("Creating the account…") {
                    account = try await sharely.call { try $0.createAccount() }
                    return "Account created."
                }
            }
            .disabled(state.busy)
        }
        Section("Join an existing account") {
            Text("On a device already in the account, open Account and copy its account ID.")
            TextField("Account ID", text: $joinUserId)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Button("Make join request") {
                state.perform("Preparing the request…") {
                    guard let userId = Data(hex: joinUserId) else {
                        throw AppError("The account ID should be 64 hexadecimal characters.")
                    }
                    joinRequest = try await sharely.call { try $0.joinRequest(userId: userId) }
                    return "Send this request to the other device and approve it there."
                }
            }
            .disabled(state.busy || joinUserId.isEmpty)
            if let joinRequest {
                Text(joinRequest).font(.caption.monospaced()).textSelection(.enabled)
                Text("The other device will show this fingerprint: \(fingerprint)")
                Button("Copy request") { UIPasteboard.general.string = joinRequest }
                ShareLink(item: joinRequest)
                Button("I approved it — join") {
                    state.perform("Joining…") {
                        guard let userId = Data(hex: joinUserId) else { throw AppError("Invalid account ID.") }
                        account = try await sharely.call { try $0.joinAccount(userId: userId) }
                        self.joinRequest = nil
                        return "This device joined the account."
                    }
                }
                .disabled(state.busy)
            }
        }
    }

    @ViewBuilder
    private func accountSections(_ account: AccountInfo) -> some View {
        Section("Account") {
            Text(account.userId.hex).font(.caption.monospaced()).textSelection(.enabled)
            Button("Copy account ID") { UIPasteboard.general.string = account.userId.hex }
            Button("Refresh devices") {
                state.perform("Refreshing…") {
                    self.account = try await sharely.call { try $0.refreshAccount() }
                    return "Device list is up to date."
                }
            }
            .disabled(state.busy)
            Button("Show plan") {
                state.perform("Loading the plan…") {
                    let entitlement = try await sharely.call { try $0.fetchEntitlement() }
                    let links = entitlement.activeShareLinks.map(String.init) ?? "unlimited"
                    plan = "Plan: \(entitlement.planId) · mailbox \(formatBytes(entitlement.mailboxQuotaBytes)) · links \(links)"
                    return nil
                }
            }
            .disabled(state.busy)
            if let plan { Text(plan) }
        }
        Section("Devices") {
            ForEach(account.devices, id: \.deviceId) { device in
                HStack {
                    VStack(alignment: .leading) {
                        Text(device.isThisDevice ? "\(device.name) (this device)" : device.name)
                        Text(device.deviceId.hex).font(.caption2.monospaced()).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if !device.isThisDevice {
                        Button("Remove", role: .destructive) { removing = device }
                            .disabled(state.busy)
                    }
                }
            }
        }
        Section("Add a device") {
            Text("On the new device, choose Join an existing account, then paste its request here.")
            TextField("Join request", text: $approveText, axis: .vertical)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .onChange(of: approveText) { _ in pending = nil }
            Button("Check request") {
                state.perform("Reading the request…") {
                    let text = approveText.trimmingCharacters(in: .whitespacesAndNewlines)
                    pending = try await sharely.call { try $0.describeJoinRequest(request: text) }
                    return "Compare the fingerprint with the new device's screen."
                }
            }
            .disabled(state.busy || approveText.isEmpty)
            if let pending {
                Text("Add “\(pending.name)”?").bold()
                Text("Fingerprint: \(pending.fingerprint)")
                Text("Approve only if this matches the fingerprint on the new device.").font(.footnote)
                Button("Fingerprints match — approve") {
                    state.perform("Approving…") {
                        let text = approveText.trimmingCharacters(in: .whitespacesAndNewlines)
                        self.account = try await sharely.call { try $0.approveDevice(request: text) }
                        approveText = ""
                        self.pending = nil
                        return "Approved. On the new device, tap “I approved it — join”."
                    }
                }
                .disabled(state.busy)
            }
        }
        Section("Delete account") {
            Text("Deletes the account and everything it stored on the server. Contacts, received files and notes stay on this device.")
                .font(.footnote)
            Button("Delete account…", role: .destructive) { deleting = true }
                .disabled(state.busy)
        }
    }
}
