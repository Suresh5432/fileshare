import StoreKit
import SwiftUI
import UIKit

struct AccountView: View {
    /// The devices only, or everything else of the account.
    let devicesOnly: Bool
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @State private var serverUrl = Sharely.shared.serverUrl ?? ""
    @State private var account: AccountInfo?
    @State private var fingerprint = ""
    @State private var usage: UsageInfo?
    @State private var plan: EntitlementInfo?
    @State private var products: [Product] = []
    /// What the server sells through the App Store; nil on a free-only server,
    /// and then no purchase is offered.
    @State private var store: StoreProductsInfo?
    @State private var joinUserId = ""
    @State private var joinRequest: String?
    @State private var approveText = ""
    @State private var pending: JoinRequestInfo?
    @State private var removing: AccountDeviceInfo?
    @State private var deleting = false
    @State private var left: AccountStatus = .noAccount
    @State private var scanningAccountId = false
    @State private var scanningRequest = false
    @State private var advanced = false

    var body: some View {
        CardForm {
            if let account {
                if devicesOnly {
                    deviceSections(account)
                } else {
                    ProfileSection {
                        self.account = nil
                        state.show("You are signed out.", success: true)
                        Task { await Myself.shared.look() }
                    }
                    accountSections(account)
                }
            } else if devicesOnly {
                Section {
                    Text("Sign in to use Sharely on more than one device.")
                    Button("Sign in or create an account") { Navigator.shared.open(.account) }
                }
            } else {
                if left == .deleted || left == .removed {
                    Section("This device left its account") {
                        Text((left == .deleted
                            ? "The account was deleted, from this device or another one."
                            : "Another device of the account removed this one.")
                            + " Contacts, received files and documents stay on this device. Create a new account or join one to send again.")
                        Button("Dismiss") {
                            state.perform("Dismissing…") {
                                try await sharely.call { try $0.dismissAccountNotice() }
                                left = .noAccount
                                return nil
                            }
                        }
                        .disabled(state.busy)
                    }
                }
                startSections
            }

            Section { StatusLine(state: state) }
        }
        .task {
            do {
                let (device, own) = try await sharely.call { ($0.deviceInfo().fingerprint, try $0.ownAccount()) }
                fingerprint = device
                account = own
                left = try await sharely.call { try $0.leftAccountStatus() }
            } catch {
                state.show(describe(error), error: true)
            }
            // Ask the server whether this device is still in its account; offline or
            // with no server set, keep what is known.
            if account != nil,
               let status = try? await sharely.call({ try $0.accountStatus() }),
               status == .deleted || status == .removed {
                await reloadAccount()
            }
        }
        .qrScanner(isPresented: $scanningAccountId) { scanned in
            if Data(hex: scanned)?.count == 32 {
                joinUserId = scanned
                state.show("Account ID scanned. Now make the join request.")
            } else {
                state.show("That QR code is not a Sharely account ID.", error: true)
            }
        }
        .qrScanner(isPresented: $scanningRequest) { scanned in
            approveText = scanned
            checkRequest(scanned)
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
                    usage = nil
                    return "Your account was deleted."
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This removes the account and all its devices, shares, links, clipboard, synced documents and plan from the server. It cannot be undone, and your other devices will be signed out. A subscription bought in the App Store must be cancelled there.")
        }
    }

    /// After a refresh fails, the device may have left the account.
    private func reloadAccount() async {
        if let loaded = try? await sharely.call({ (try $0.ownAccount(), try $0.leftAccountStatus()) }) {
            account = loaded.0
            left = loaded.1
        }
    }

    private func checkRequest(_ request: String) {
        let text = request.trimmingCharacters(in: .whitespacesAndNewlines)
        state.perform("Reading the request…") {
            pending = try await sharely.call { try $0.describeJoinRequest(request: text) }
            return "Compare the fingerprint with the new device's screen."
        }
    }

    @ViewBuilder
    private var startSections: some View {
        SignInSections(state: state) { account = $0 }
        advancedSwitch
        if advanced { startAdvanced }
    }

    private var advancedSwitch: some View {
        Section { Toggle("Show advanced", isOn: $advanced) }
    }

    @ViewBuilder
    private var startAdvanced: some View {
        Section("Without a password") {
            Text("Create a new account with this device only. You can add a password later.")
            Button("Create without a password") {
                state.perform("Creating the account…") {
                    account = try await sharely.call { try $0.createAccount() }
                    await Push.register()
                    return "Account created."
                }
            }
            .disabled(state.busy)
        }
        Section("Join an existing account") {
            Text("On a device already in the account, open Me, then My devices: scan the QR code it shows under Add a device, or copy its account ID.")
            if canScanQrCodes {
                Button("Scan account ID") { scanningAccountId = true }.disabled(state.busy)
            }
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
                Text("On the other device, tap Scan join request and point it here.")
                QrImage(text: joinRequest)
                Text(joinRequest).font(.caption.monospaced()).textSelection(.enabled)
                Text("The other device will show this fingerprint: \(fingerprint)")
                Button("Copy request") { UIPasteboard.general.string = joinRequest }
                ShareLink(item: joinRequest)
                Button("I approved it — join") {
                    state.perform("Joining…") {
                        guard let userId = Data(hex: joinUserId) else { throw AppError("Invalid account ID.") }
                        account = try await sharely.call { try $0.joinAccount(userId: userId) }
                        await Push.register()
                        self.joinRequest = nil
                        return "This device joined the account."
                    }
                }
                .disabled(state.busy)
            }
        }
        serverSection
    }

    @ViewBuilder
    private var serverSection: some View {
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
    }

    @ViewBuilder
    private func accountSections(_ account: AccountInfo) -> some View {
        Section("Usage") {
            Button("Show usage") {
                state.perform("Loading usage…") {
                    usage = try await sharely.call { try $0.fetchUsage() }
                    return nil
                }
            }
            .disabled(state.busy)
        }
        if let usage {
            Section("Usage (\(usage.planId) plan)") {
                ForEach(usage.lines, id: \.title) { line in
                    VStack(alignment: .leading, spacing: 4) {
                        Text(line.title).font(.headline)
                        Text(line.detail).foregroundStyle(line.limitReached ? Color.red : Color.primary)
                        ProgressView(value: min(max(line.fraction, 0), 1))
                            .tint(line.limitReached ? Color.red : Color.sharely)
                        Text(line.rules).font(.footnote).foregroundStyle(.secondary)
                        if line.limitReached {
                            Text(line.explanation).font(.footnote).foregroundStyle(.red)
                        }
                    }
                }
                Text("Sending nearby or over the internet does not count and has no limit.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        }
        planSection
        advancedSwitch
        if advanced {
            Section("Account ID") {
                Text(account.userId.hex).font(.caption.monospaced()).textSelection(.enabled)
                Button("Copy account ID") { UIPasteboard.general.string = account.userId.hex }
            }
            serverSection
        }
        Section("Delete account") {
            Text("Deletes the account and everything it stored on the server. Contacts, received files and notes stay on this device.")
                .font(.footnote)
            Button("Delete account…", role: .destructive) { deleting = true }
                .disabled(state.busy)
        }
    }

    @ViewBuilder
    private func deviceSections(_ account: AccountInfo) -> some View {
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
            Button("Refresh devices") {
                state.perform("Refreshing…") {
                    do {
                        self.account = try await sharely.call { try $0.refreshAccount() }
                    } catch {
                        await reloadAccount()
                        throw error
                    }
                    return "Device list is up to date."
                }
            }
            .disabled(state.busy)
        }
        Section("Add a device") {
            Text("1. On the new device, open Me, then Account and settings, show advanced, tap Scan account ID and scan this:")
            QrImage(text: account.userId.hex)
            Text("2. Make the join request there, then scan the code it shows.")
            if canScanQrCodes {
                Button("Scan join request") { scanningRequest = true }.disabled(state.busy)
            }
            Text("Or paste the request:").font(.footnote)
            TextField("Join request", text: $approveText, axis: .vertical)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .onChange(of: approveText) { _ in pending = nil }
            Button("Check request") { checkRequest(approveText) }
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
    }
}

extension AccountView {
    /// The account's plan, and buying or managing the paid one in the App Store.
    @ViewBuilder
    var planSection: some View {
        Section("Plan") {
            if let plan {
                let paid = plan.planId != "free"
                Text(paid ? "Paid plan" : "Free plan").font(.headline)
                if paid, let until = plan.validUntil {
                    Text("Paid up to \(Date(timeIntervalSince1970: TimeInterval(until)).formatted(date: .abbreviated, time: .omitted))")
                        .font(.footnote)
                }
                if paid {
                    Button("Manage subscription") {
                        if let url = URL(string: "https://apps.apple.com/account/subscriptions") {
                            UIApplication.shared.open(url)
                        }
                    }
                }
            }
            if let store, products.isEmpty {
                Button("See the paid plan") {
                    state.perform("Loading plans…") {
                        products = try await Product.products(for: store.productIds)
                        return products.isEmpty ? "No plan is on sale in the App Store yet." : nil
                    }
                }
                .disabled(state.busy)
            }
            ForEach(products, id: \.id) { product in
                Button("Subscribe: \(product.displayName), \(product.displayPrice)") {
                    buy(product)
                }
                .disabled(state.busy || plan?.planId != "free")
            }
            if store != nil {
                Button("Restore purchases") {
                    state.perform("Restoring purchases…") {
                        try await AppStore.sync()
                        for await result in StoreKit.Transaction.currentEntitlements {
                            await StorePurchases.shared.deliver(result)
                        }
                        plan = try await sharely.call { try $0.fetchEntitlement() }
                        return plan?.planId == "free" ? "No subscription found for this Apple ID." : "Paid plan restored."
                    }
                }
                .disabled(state.busy)
            }
        }
        .task {
            plan = try? await sharely.call { try $0.fetchEntitlement() }
            store = (try? await sharely.call { try $0.purchaseOptions() })?.storekit
        }
    }

    private func buy(_ product: Product) {
        state.perform("Opening the App Store…") {
            guard let token = store?.accountToken, let accountToken = UUID(uuidString: token) else {
                throw AppError("Load the plans again and retry.")
            }
            switch try await product.purchase(options: [.appAccountToken(accountToken)]) {
            case .success(let verification):
                guard let entitlement = await StorePurchases.shared.deliver(verification) else {
                    throw AppError("The purchase went through, but the server could not confirm it yet. Sharely will try again on its next start.")
                }
                plan = entitlement
                return "Paid plan active."
            case .pending:
                return "The purchase is waiting for approval. The plan starts once it is approved."
            case .userCancelled:
                return nil
            @unknown default:
                return nil
            }
        }
    }
}
