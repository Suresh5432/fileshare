import SwiftUI

/// Signing in, a new account, or a forgotten password: one at a time.
struct SignInSections: View {
    @ObservedObject var state: ActionState
    let entered: (AccountInfo) -> Void

    private enum Step { case signIn, full, signUp, code, forgot, reset }
    @State private var step = Step.signIn
    @State private var name = ""
    @State private var email = ""
    @State private var username = ""
    @State private var password = ""
    @State private var code = ""
    @State private var devices: [AccountDeviceInfo] = []

    var body: some View {
        switch step {
        case .signIn:
            Section {
                PlainField("Email address or username", text: $name).textContentType(.username)
                SecureField("Password", text: $password).textContentType(.password)
                ActionButton("Sign in", state: state) { signIn(replace: nil) }.disabled(state.busy || name.isEmpty || password.isEmpty)
                Button("Create an account") { go(.signUp) }
                Button("Forgot password?") { go(.forgot) }
            } header: {
                Text("Sign in")
            } footer: {
                Text("Use the same username or email address and password as on the website.")
            }
        case .full:
            Section {
                ForEach(devices, id: \.deviceId) { device in
                    Button("Remove \(device.name)", role: .destructive) { signIn(replace: device.deviceId) }.disabled(state.busy)
                }
                Button("Back") { go(.signIn) }
            } header: {
                Text("Choose a device to remove")
            } footer: {
                Text("Your plan allows no more devices. Remove one to sign in here; files it already has stay on it.")
            }
        case .signUp:
            Section {
                PlainField("Email address", text: $email).keyboardType(.emailAddress).textContentType(.emailAddress)
                PlainField("Username", text: $username).textContentType(.username)
                SecureField("New password", text: $password).textContentType(.newPassword)
                ActionButton("Create account", state: state) { signUp() }
                    .disabled(state.busy || email.isEmpty || username.isEmpty || password.isEmpty)
                Button("I have an account") { go(.signIn) }
            } header: {
                Text("Create an account")
            } footer: {
                Text("The password needs at least 10 characters. The server never sees it.")
            }
        case .code:
            Section {
                TextField("Code", text: $code).keyboardType(.numberPad).textContentType(.oneTimeCode)
                ActionButton("Confirm", state: state) { create(code: trimmed(code)) }.disabled(state.busy || code.isEmpty)
                Button("Back") { go(.signUp) }
            } header: {
                Text("Confirm your email address")
            } footer: {
                Text("Type the 6 digits we sent to \(trimmed(email)).")
            }
        case .forgot:
            Section("Forgot password") {
                PlainField("Email address or username", text: $name).textContentType(.username)
                ActionButton("Send a code", state: state) { sendCode() }.disabled(state.busy || name.isEmpty)
                Button("Back") { go(.signIn) }
            }
        case .reset:
            Section("Set a new password") {
                TextField("Code", text: $code).keyboardType(.numberPad).textContentType(.oneTimeCode)
                SecureField("New password", text: $password).textContentType(.newPassword)
                ActionButton("Set password", state: state) { reset() }.disabled(state.busy || code.isEmpty || password.isEmpty)
                Button("Back") { go(.forgot) }
            }
        }
    }

    private func trimmed(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func go(_ next: Step) {
        step = next
        code = ""
        password = ""
        state.show(nil)
    }

    private func enter(_ account: AccountInfo) async {
        password = ""
        entered(account)
        await Push.register()
    }

    private func signIn(replace: Data?) {
        let (who, secret) = (trimmed(name), password)
        state.perform("Signing in…") {
            do {
                await enter(try await Sharely.shared.call { try $0.signInWithPassword(name: who, password: secret, replace: replace) })
                return "You are signed in."
            } catch SharelyError.LimitReached(let message) {
                devices = try await Sharely.shared.call { try $0.devicesWithPassword(name: who, password: secret) }
                if devices.isEmpty { throw AppError(message) }
                step = .full
                return nil
            }
        }
    }

    private func signUp() {
        let (address, who, secret) = (trimmed(email), trimmed(username), password)
        state.perform("Creating the account…") {
            if try await Sharely.shared.call({ try $0.sendSignUpCode(email: address, username: who, password: secret) }) {
                code = ""
                step = .code
                return "We sent a code to your email address."
            }
            await enter(try await Sharely.shared.call {
                try $0.createAccountWithPassword(email: address, username: who, password: secret, code: nil)
            })
            return "Account created."
        }
    }

    private func create(code: String) {
        let (address, who, secret) = (trimmed(email), trimmed(username), password)
        state.perform("Creating the account…") {
            await enter(try await Sharely.shared.call {
                try $0.createAccountWithPassword(email: address, username: who, password: secret, code: code)
            })
            return "Account created."
        }
    }

    private func sendCode() {
        let who = trimmed(name)
        state.perform("Sending the code…") {
            try await Sharely.shared.call { try $0.sendResetCode(name: who) }
            go(.reset)
            return "If there is an account with that name, a code is on its way."
        }
    }

    private func reset() {
        let (who, digits, secret) = (trimmed(name), trimmed(code), password)
        state.perform("Setting the password…") {
            await enter(try await Sharely.shared.call { try $0.resetPassword(name: who, code: digits, password: secret) })
            return "Your password is changed, and you are signed in."
        }
    }
}

/// For names and addresses, which no keyboard should correct.
private struct PlainField: View {
    let label: String
    @Binding var text: String

    init(_ label: String, text: Binding<String>) {
        self.label = label
        _text = text
    }

    var body: some View {
        TextField(label, text: $text).textInputAutocapitalization(.never).autocorrectionDisabled()
    }
}

/// Who this account is to others, what it sent and received, and how it is signed in to.
struct ProfileSection: View {
    let signedOut: () -> Void
    @StateObject private var state = ActionState()
    @State private var profile: ProfileInfo?
    @State private var login: LoginInfo?

    var body: some View {
        Section {
            if let mine = profile {
                HStack(spacing: 14) {
                    Face(avatar: mine.avatar, name: mine.username ?? "?", size: 72)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(mine.username ?? "No username yet").font(.headline)
                        if let email = mine.email { Text(email).font(.subheadline) }
                        Text("Since \(Date(timeIntervalSince1970: TimeInterval(mine.createdAt)).formatted(date: .abbreviated, time: .omitted))")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }
                HStack(alignment: .top) {
                    totals("sent", mine.sent)
                    totals("received", mine.received)
                }
                change("Change picture", .picture)
                if login != nil { change("Change email", .email) }
                change(login == nil ? "Set a password" : "Change password", .password)
                if mine.sent.files + mine.received.files > 0 {
                    ConfirmButton(
                        title: "Clear totals", question: "Clear the totals?",
                        text: "The counts of what you sent and received start again, on the website too.", yes: "Clear"
                    ) {
                        state.perform("Clearing…") {
                            try await Sharely.shared.call { try $0.clearProfileHistory() }
                            await load()
                            return "Cleared."
                        }
                    }
                }
                if login != nil { change("Sign out", .signOut, role: .destructive) }
            }
            StatusLine(state: state)
        } header: {
            Text("Profile").task { await load() }
        }
    }

    private func change(_ title: String, _ kind: ProfileSheet.Kind, role: ButtonRole? = nil) -> some View {
        SheetButton(title: title, role: role) {
            ProfileSheet(kind: kind, login: login, avatar: profile?.avatar) {
                if kind == .signOut { signedOut() } else { Task { await load() } }
            }
        }
    }

    private func load() async {
        do {
            (profile, login) = try await Sharely.shared.call { (try $0.profile(), try $0.loginInfo()) }
            await Myself.shared.look()
        } catch {
            if !Task.isCancelled { state.show(describe(error), error: true) }
        }
    }

    private func totals(_ label: String, _ totals: ProfileTotals) -> some View {
        let seconds = max(1, totals.durationMs / 1000)
        return VStack(alignment: .leading, spacing: 2) {
            Text("\(totals.files)").font(.title2.bold())
            Text("\(totals.files == 1 ? "file" : "files") \(label)")
            Text(totals.files == 0 ? "None yet" : "\(formatBytes(totals.sizeBytes)) in \(seconds < 60 ? "\(seconds) s" : "\(seconds / 60) min")")
                .font(.footnote)
                .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Changing one thing of the profile or the way it is signed in to.
private struct ProfileSheet: View {
    enum Kind { case picture, email, password, signOut }

    let kind: Kind
    let login: LoginInfo?
    let avatar: UInt16?
    let done: () -> Void
    @Environment(\.dismiss) private var dismiss
    @StateObject private var state = ActionState()
    @State private var email = ""
    @State private var username = ""
    @State private var password = ""
    @State private var code = ""
    /// The address a code went to.
    @State private var sentTo: String?
    /// Not on the device whose key the password opens: that one only steps aside.
    @State private var asksPassword = true

    private var title: String {
        switch kind {
        case .picture: return "Choose a picture"
        case .email: return "Change email address"
        case .password: return login == nil ? "Set a password" : "Change password"
        case .signOut: return "Sign out"
        }
    }

    private var asksEmail: Bool { kind == .email || (kind == .password && login == nil) }

    var body: some View {
        NavigationStack {
            CardForm {
                if kind == .picture { pictures } else { fields }
                Section { StatusLine(state: state) }
            }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
        }
        .tint(Color.sharely)
        .task {
            guard kind == .signOut else { return }
            asksPassword = (try? await Sharely.shared.call { try $0.signOutNeedsPassword() }) ?? true
        }
    }

    private var pictures: some View {
        Section {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 62))], spacing: 10) {
                ForEach(avatars(), id: \.number) { one in
                    Button { choose(one.number) } label: {
                        Face(avatar: one.number, name: one.label, size: 58)
                            .overlay(Circle().stroke(Color.sharely, lineWidth: one.number == avatar ? 3 : 0))
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel(one.label)
                }
            }
            if avatar != nil { Button("Use no picture") { choose(nil) } }
        } footer: {
            Text("Friends, groups and people nearby see it.")
        }
        .disabled(state.busy)
    }

    private var fields: some View {
        Section {
            if asksEmail {
                PlainField(kind == .email ? "New email address" : "Email address", text: $email)
                    .keyboardType(.emailAddress)
                    .textContentType(.emailAddress)
            }
            if kind == .password && login == nil { PlainField("Username", text: $username).textContentType(.username) }
            if asksPassword {
                SecureField(kind == .password ? "New password" : "Your password", text: $password)
                    .textContentType(kind == .password ? .newPassword : .password)
            }
            if sentTo != nil { TextField("Code from the email", text: $code).keyboardType(.numberPad).textContentType(.oneTimeCode) }
            ActionButton(kind == .signOut ? "Sign out" : "Save", state: state) { save() }
                .disabled(state.busy || (asksPassword && password.isEmpty) || (asksEmail && email.isEmpty))
        } footer: {
            if kind == .signOut {
                Text("This device leaves the account. Received files, contacts and notes stay on it, and your password brings it back.")
            } else if kind == .password && login == nil {
                Text("With a password you can sign in on other devices and on the website, and friends can find you by your username.")
            }
        }
    }

    private func finish() {
        dismiss()
        done()
    }

    private func choose(_ number: UInt16?) {
        state.perform("Saving…") {
            try await Sharely.shared.call { try $0.setAvatar(avatar: number) }
            finish()
            return nil
        }
    }

    private func save() {
        let (kind, login, secret) = (kind, login, password)
        let address = email.trimmingCharacters(in: .whitespacesAndNewlines)
        let who = username.trimmingCharacters(in: .whitespacesAndNewlines)
        let digits = code.trimmingCharacters(in: .whitespacesAndNewlines)
        state.perform(kind == .signOut ? "Signing out…" : "Saving…") {
            if asksEmail && sentTo != address, try await Sharely.shared.call({ try $0.sendEmailCode(email: address) }) {
                sentTo = address
                return "We sent a code to \(address). Type it above and save again."
            }
            try await Sharely.shared.call { client in
                let typed = digits.isEmpty ? nil : digits
                switch kind {
                case .email: try client.changeEmail(email: address, password: secret, code: typed)
                case .signOut: try client.signOut(password: secret)
                default:
                    try client.setLogin(
                        email: login?.email ?? address, username: login?.username ?? who, password: secret, code: typed
                    )
                }
            }
            finish()
            return nil
        }
    }
}
