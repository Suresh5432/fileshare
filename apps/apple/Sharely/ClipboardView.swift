import SwiftUI
import UIKit

/// Clipboard sync with the account's other devices. Items from other devices are
/// applied while this screen is open.
struct ClipboardView: View {
    private let sharely = Sharely.shared
    @StateObject private var state = ActionState()
    @State private var enabled: Bool?
    @State private var lastReceived: String?

    var body: some View {
        GlassForm {
            Section {
                Toggle("Sync the clipboard with my devices", isOn: Binding(
                    get: { enabled == true },
                    set: { on in setEnabled(on) }
                ))
                .disabled(enabled == nil || state.busy)
                Text("Items are end-to-end encrypted, go only to your own devices and are deleted from the server after 10 minutes.")
                    .font(.footnote)
                ActionButton("Send what I copied", state: state) { sendClipboard() }
                    .disabled(enabled != true || state.busy)
            }
            if let lastReceived {
                Section("Received and copied") {
                    Text(lastReceived.count > 300 ? String(lastReceived.prefix(300)) + "…" : lastReceived)
                }
            }
            Section { StatusLine(state: state) }
        }
        .task { enabled = (try? await sharely.call { try $0.clipboardSyncEnabled() }) ?? false }
        .task(id: enabled) {
            guard enabled == true else { return }
            while !Task.isCancelled {
                do {
                    let clip = try await sharely.call { try $0.receiveClipboard(waitSeconds: 20) }
                    if let clip, clip.mime.hasPrefix("text/"), let text = String(data: clip.data, encoding: .utf8) {
                        UIPasteboard.general.string = text
                        lastReceived = text
                    }
                } catch {
                    state.show(describe(error), error: true)
                    try? await Task.sleep(nanoseconds: 10_000_000_000)
                }
            }
        }
    }

    private func setEnabled(_ on: Bool) {
        state.perform(on ? "Turning on…" : "Turning off…") {
            let hasServer = sharely.serverUrl != nil
            try await sharely.call { client in
                try client.setClipboardSync(enabled: on)
                // Nothing copied earlier should linger on the server.
                if !on && hasServer { try client.clearServerClipboard() }
            }
            enabled = on
            return on ? "On. Keep this screen open to receive." : "Off."
        }
    }

    private func sendClipboard() {
        guard let text = UIPasteboard.general.string, !text.isEmpty else {
            state.show("The clipboard has no text.", error: true)
            return
        }
        state.perform("Sending…") {
            _ = try await sharely.call { try $0.sendClipboard(mime: "text/plain", data: Data(text.utf8)) }
            return "Sent to your other devices."
        }
    }
}
