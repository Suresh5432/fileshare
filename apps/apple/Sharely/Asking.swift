import SwiftUI

/// Asks the user whether to take a file from someone nearby who is not known.
@MainActor
final class Asking: ObservableObject {
    static let shared = Asking()

    @Published private(set) var file: OfferedFile?
    private var answer: Answer?

    fileprivate func ask(_ file: OfferedFile, _ answer: Answer) {
        self.answer = answer
        self.file = file
        if UIApplication.shared.applicationState != .active {
            Notices.show(
                id: "offer", title: "\(file.saidName.isEmpty ? "A device nearby" : file.saidName) wants to send you a file",
                text: "Open Sharely to accept or decline it."
            )
        }
    }

    func reply(_ yes: Bool) {
        answer?.give(yes)
        answer = nil
        file = nil
        Notices.remove(id: "offer")
    }

    /// One answer, for the thread that waits for it.
    fileprivate final class Answer: @unchecked Sendable {
        private let ready = DispatchSemaphore(value: 0)
        private let lock = NSLock()
        private var yes = false

        func give(_ yes: Bool) {
            lock.lock()
            self.yes = yes
            lock.unlock()
            ready.signal()
        }

        func wait(seconds: Double) -> Bool {
            guard ready.wait(timeout: .now() + seconds) == .success else { return false }
            lock.lock()
            defer { lock.unlock() }
            return yes
        }
    }
}

/// What the client calls, on the thread of the transfer.
final class Asker: StrangerAsker, @unchecked Sendable {
    /// How long the sender is kept waiting.
    private static let seconds = 90.0

    func take(file: OfferedFile) -> Bool {
        let answer = Asking.Answer()
        Task { @MainActor in Asking.shared.ask(file, answer) }
        let yes = answer.wait(seconds: Self.seconds)
        // Also when nobody answered.
        Task { @MainActor in Asking.shared.reply(yes) }
        return yes
    }
}

/// The question itself.
struct AskAboutFile: View {
    @ObservedObject private var asking = Asking.shared
    @ObservedObject private var met = Met.shared

    var body: some View {
        if let file = asking.file {
            let account = met.people[file.deviceId.hex].flatMap { $0.userId == nil ? nil : $0 }
            let name = account?.name ?? (file.saidName.isEmpty ? "A device nearby" : file.saidName)
            Card {
                VStack(alignment: .leading, spacing: 10) {
                    Text("\(name) wants to send you a file").font(.headline)
                    Text("\(file.fileName.isEmpty ? "Unknown file" : file.fileName) · up to \(formatBytes(file.sizeBytes))")
                    Text(
                        account != nil
                            ? "They are on this Wi-Fi, and not one of your friends."
                            : "You do not know this device, and nothing proves the name it gives."
                    )
                    .font(.footnote)
                    HStack {
                        Button("Accept") { asking.reply(true) }.buttonStyle(PillStyle(strong: true))
                        Button("Decline") { asking.reply(false) }.buttonStyle(PillStyle())
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(16)
            }
            .task(id: file.deviceId) { await met.look([file.deviceId]) }
        }
    }
}

/// Who finds this phone nearby: everyone, whose files are asked about first, or people the
/// user knows.
struct WhoCanSend: View {
    @Binding var knownOnly: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Picker("Who can send to you", selection: $knownOnly) {
                Text("Everyone nearby").tag(false)
                Text("People I know").tag(true)
            }
            .pickerStyle(.segmented)
            Text(
                knownOnly
                    ? "Only your devices, friends and contacts can send. Others on this Wi-Fi are refused."
                    : "Your devices, friends and contacts send at once. For anyone else on this Wi-Fi you are asked first."
            )
            .font(.footnote)
            .foregroundStyle(.secondary)
        }
    }
}
