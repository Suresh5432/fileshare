import UIKit
import UserNotifications

/// What iOS tells the app outside its screens: launches, push tokens, pushes and
/// finished background uploads.
final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        BackgroundWork.shared.register()
        Push.start()
        UNUserNotificationCenter.current().delegate = self
        return true
    }

    /// A tap on a notice of a message or a request leads to it.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler done: @escaping () -> Void
    ) {
        if let about = response.notification.request.content.userInfo["about"] as? String {
            DispatchQueue.main.async { Chats.shared.tapped = about }
        }
        done()
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data) {
        Push.received(token: token)
    }

    func application(
        _ application: UIApplication,
        didReceiveRemoteNotification push: [AnyHashable: Any],
        fetchCompletionHandler done: @escaping (UIBackgroundFetchResult) -> Void
    ) {
        let active = application.applicationState == .active
        switch push["kind"] as? String {
        case "clipboard" where active:
            Task {
                await Push.fetchClipboard()
                done(.newData)
            }
        case "mailbox_share" where active:
            // The Inbox shows it; nothing is received behind the user's back.
            NotificationCenter.default.post(name: .mailboxChanged, object: nil)
            done(.newData)
        case "signal":
            DispatchQueue.global(qos: .userInitiated).async {
                let checked = (try? DirectRequests.check(announce: !active)) != nil
                DispatchQueue.main.async { done(checked ? .newData : .failed) }
            }
        case "chat" where active:
            // The open app hears of messages and requests by itself.
            done(.noData)
        case "chat", "mailbox_share", "sync_doc":
            let timer = Task {
                try await Task.sleep(nanoseconds: UInt64(BackgroundWork.pushSeconds * 1_000_000_000))
                BackgroundWork.shared.stop()
            }
            BackgroundWork.shared.run { succeeded in
                timer.cancel()
                DispatchQueue.main.async { done(succeeded ? .newData : .failed) }
            }
        default:
            done(.noData)
        }
    }

    func application(
        _ application: UIApplication,
        handleEventsForBackgroundURLSession identifier: String,
        completionHandler: @escaping () -> Void
    ) {
        guard identifier == BackgroundUploads.identifier else {
            completionHandler()
            return
        }
        BackgroundUploads.shared.handleEvents(completionHandler)
    }
}
