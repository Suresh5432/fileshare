import SwiftUI

/// Who the devices are that files were exchanged with, when they are no contacts.
@MainActor
final class Met: ObservableObject {
    static let shared = Met()

    /// By device, in hex.
    @Published private(set) var people: [String: MetPerson] = [:]

    /// Ask about these devices. What cannot be found out stays as it was.
    func look(_ devices: [Data]) async {
        var seen = Set<String>()
        let asked = Array(devices.filter { $0.count == 16 && seen.insert($0.hex).inserted }.prefix(100))
        guard !asked.isEmpty else { return }
        guard let found = try? await Sharely.shared.call({ try $0.peopleMet(deviceIds: asked) }) else { return }
        for one in found { people[one.deviceId.hex] = one }
    }
}

/// Offer to ask someone who is no friend yet, as the website does after a transfer.
struct AddFriend: View {
    let person: MetPerson
    let done: () -> Void
    @StateObject private var state = ActionState()

    var body: some View {
        Card {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 12) {
                    Face(avatar: person.avatar, name: person.name, size: 44)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Add \(person.name) as a friend?").font(.body.weight(.semibold))
                        Text("Then you can send to each other anywhere, and chat").font(.footnote).foregroundStyle(.secondary)
                    }
                }
                HStack {
                    Button("Add friend") { ask() }.buttonStyle(PillStyle(strong: true)).disabled(state.busy)
                    Button("Not now") { done() }.buttonStyle(PillStyle())
                }
                if state.isError, let problem = state.message { Text(problem).font(.footnote).foregroundStyle(.red) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
        }
    }

    private func ask() {
        let name = person.name
        state.perform("Asking…") {
            _ = try await Sharely.shared.call { try $0.askPerson(name: name) }
            try? await Chats.shared.look()
            done()
            return nil
        }
    }
}
