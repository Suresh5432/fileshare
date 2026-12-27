import Darwin
import SwiftUI

struct StartupProblemView: View {
    let message: String
    @State private var confirming = false
    @State private var erasing = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Sharely cannot open")
                .font(.title2.bold())
            Text(message)
            Text("This device's keys are sealed by the Keychain and could not be unlocked. If the problem stays, you can start over as a new device.")
            Button("Start over as a new device…", role: .destructive) {
                confirming = true
            }
            .disabled(erasing)
            if erasing {
                ProgressView("Erasing…")
            }
            Spacer()
        }
        .padding()
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.page.ignoresSafeArea())
        .alert("Start over?", isPresented: $confirming) {
            Button("Erase and start over", role: .destructive) {
                erasing = true
                Task.detached(priority: .userInitiated) {
                    Sharely.eraseThisDevice()
                    await MainActor.run {
                        exit(0)
                    }
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This erases this device's keys, contacts, received files, notes and settings. Your account's other devices keep theirs. Join your account again from here afterwards. It cannot be undone.")
        }
    }
}
