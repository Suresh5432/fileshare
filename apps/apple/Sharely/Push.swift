import UIKit

/// Wake-ups through Apple's push service. A push says only what kind of thing is
/// waiting and its id; the app then fetches it from Sharely's server with its own
/// sign-in. Apple never sees a name, a sender or any content.
@MainActor
enum Push {
    /// This launch's token from iOS, in hex.
    private static var token: String?

    /// Ask iOS for a token; it may change, so at every launch. Needs no permission from
    /// the user: these pushes show nothing themselves.
    static func start() {
        guard AppSettings.push else { return }
        UIApplication.shared.registerForRemoteNotifications()
    }

    static func received(token data: Data) {
        token = data.hex
        Task { await register() }
    }

    /// Give the server the token. Without an account there is nobody to wake yet: this
    /// is called again when there is. If it fails, the next launch tries again.
    static func register() async {
        guard AppSettings.push, let token, Sharely.shared.serverUrl != nil else { return }
        _ = try? await Sharely.shared.call { client in
            guard try client.ownAccount() != nil else { return }
            try client.registerPushToken(platform: "apns", token: token)
        }
    }

    /// The switch in Settings moved.
    static func switched() async {
        if AppSettings.push {
            if token == nil { start() } else { await register() }
            return
        }
        // The token is useless from here on, whether or not the server hears of it.
        UIApplication.shared.unregisterForRemoteNotifications()
        token = nil
        _ = try? await Sharely.shared.call { try $0.unregisterPushToken() }
    }

    /// Copied text on another device: iOS lets only the app on screen use the clipboard.
    static func fetchClipboard() async {
        let clip = try? await Sharely.shared.call { client -> ClipboardClip? in
            guard try client.clipboardSyncEnabled() else { return nil }
            return try client.receiveClipboard(waitSeconds: 0)
        }
        if let clip, clip.mime.hasPrefix("text/"), let text = String(data: clip.data, encoding: .utf8) {
            UIPasteboard.general.string = text
        }
    }
}

extension Notification.Name {
    static let mailboxChanged = Notification.Name("sharely.mailbox-changed")
}
