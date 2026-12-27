import Foundation

/// Another device wants to send a file straight to this one, and waits for a yes.
struct DirectRequest: Codable, Identifiable {
    /// Device id, in hex.
    let id: String
    let name: String
    /// Unix seconds, by the sender's clock.
    let sentAt: UInt64

    var isCurrent: Bool {
        Double(sentAt) + Double(DirectRequests.senderWaits) > Date().timeIntervalSince1970
    }
}

/// Direct sends on offer, kept until they are answered or out of date. The server hands
/// out each one once, so they are saved in case the app ends.
enum DirectRequests {
    /// How long a sender waits, in seconds, and so how long a request counts. As on
    /// Android.
    static let senderWaits: UInt32 = 300
    /// How long this device waits after accepting: the sender is already there.
    static let receiverWaits: UInt32 = 120
    private static let key = "sharely.direct-requests"
    private static let lock = NSLock()

    static var waiting: [DirectRequest] {
        lock.lock()
        defer { lock.unlock() }
        return saved()
    }

    /// Ask the server whether another device wants to send. Blocks, so not on the main
    /// thread. `announce` for when no screen is showing.
    static func check(announce: Bool) throws {
        let sharely = Sharely.shared
        guard sharely.serverUrl != nil, try sharely.callNow({ try $0.ownAccount() }) != nil else { return }
        while true {
            let signals = try sharely.callNow { try $0.receiveSignals() }
            if signals.isEmpty { return }
            for signal in signals where signal.kind == "sharely.receive" {
                let contact = try signal.contactId.flatMap { id in
                    try sharely.callNow { try $0.listContacts() }.first { $0.contactId == id }
                }
                let request = DirectRequest(
                    id: signal.senderDeviceId.hex, name: contact?.name ?? "Your device \(signal.senderName)",
                    sentAt: signal.sentAt
                )
                guard request.isCurrent else { continue }
                update { $0.filter { $0.id != request.id } + [request] }
                if announce, (try? sharely.callNow { try $0.noticeChoices().files }) ?? true {
                    Notices.show(
                        id: "request-\(request.id)", title: "\(request.name) wants to send you a file",
                        text: "Open Sharely to accept it. They wait about \(senderWaits / 60) minutes."
                    )
                }
            }
        }
    }

    /// The user answered this request, either way.
    static func remove(_ request: DirectRequest) {
        update { $0.filter { $0.id != request.id } }
        Notices.remove(id: "request-\(request.id)")
    }

    private static func update(_ change: ([DirectRequest]) -> [DirectRequest]) {
        lock.lock()
        UserDefaults.standard.set(try? JSONEncoder().encode(change(saved())), forKey: key)
        lock.unlock()
        DispatchQueue.main.async {
            NotificationCenter.default.post(name: .directRequestsChanged, object: nil)
        }
    }

    private static func saved() -> [DirectRequest] {
        guard let data = UserDefaults.standard.data(forKey: key),
              let requests = try? JSONDecoder().decode([DirectRequest].self, from: data) else { return [] }
        return requests.filter(\.isCurrent)
    }
}

extension Notification.Name {
    static let directRequestsChanged = Notification.Name("sharely.direct-requests-changed")
}
