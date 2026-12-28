import BackgroundTasks
import Foundation
import UIKit
import UserNotifications

/// What Sharely does while it is not on screen: tell of files waiting in the mailbox,
/// or receive them if the user turned that on, and sync notes and folders. iOS decides
/// when: soon after a push (`Push`), and now and then without one.
///
/// Nearby transfers are not here: iOS lets no app listen on the network while it is
/// suspended. One that is running when the user leaves gets a little more time
/// (`ExtraTime`).
final class BackgroundWork: @unchecked Sendable {
    static let shared = BackgroundWork()
    /// Both are listed in Info.plist. The first gets some seconds, the second minutes,
    /// usually at night.
    static let refreshTask = "dev.sharely.ios.refresh"
    static let receiveTask = "dev.sharely.ios.receive"
    /// iOS gives a push about 30 seconds.
    static let pushSeconds: TimeInterval = 25
    private static let announcedKey = "sharely.announced-shares"

    /// One run at a time: two would download the same file twice.
    private let queue = DispatchQueue(label: "dev.sharely.background-work", qos: .utility)
    private let lock = NSLock()
    private var watch: TransferWatch?
    private var stopped = false

    /// Must be called before the app has finished launching.
    func register() {
        for identifier in [Self.refreshTask, Self.receiveTask] {
            _ = BGTaskScheduler.shared.register(forTaskWithIdentifier: identifier, using: nil) { task in
                self.schedule()
                task.expirationHandler = { self.stop() }
                self.run { succeeded in task.setTaskCompleted(success: succeeded) }
            }
        }
    }

    /// Ask iOS for the next runs. Asking again replaces the earlier request.
    func schedule() {
        guard Sharely.shared.serverUrl != nil else { return }
        let refresh = BGAppRefreshTaskRequest(identifier: Self.refreshTask)
        refresh.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
        try? BGTaskScheduler.shared.submit(refresh)
        guard AppSettings.receiveByItself else {
            BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: Self.receiveTask)
            return
        }
        // For files too large for the short runs, which each go on where the last stopped.
        let receive = BGProcessingTaskRequest(identifier: Self.receiveTask)
        receive.requiresNetworkConnectivity = true
        try? BGTaskScheduler.shared.submit(receive)
    }

    /// End the run now; what arrived of a file is kept for the next.
    func stop() {
        lock.lock()
        stopped = true
        let running = watch
        lock.unlock()
        running?.cancel()
    }

    /// Do what there is to do, then report whether the server could be reached.
    func run(_ done: @escaping @Sendable (Bool) -> Void) {
        lock.lock()
        stopped = false
        lock.unlock()
        queue.async {
            do {
                try self.work()
                done(true)
            } catch {
                done(false)
            }
        }
    }

    private func work() throws {
        let sharely = Sharely.shared
        guard sharely.serverUrl != nil, try sharely.callNow({ try $0.ownAccount() }) != nil else { return }
        // Whether or not this works, there may be files in the mailbox.
        try? DirectRequests.check(announce: true)
        // New messages too, and which files the chats save by themselves.
        let fromChats = (try? Chats.lookInBackground()) ?? []
        if AppSettings.backgroundDocumentSync {
            _ = try sharely.callNow { try $0.syncDocuments(waitSeconds: 0) }
        }
        // Files of a synced folder open from the folder; a stranger's cannot be received.
        let waiting = try sharely.callNow { try $0.mailboxInbox() }
            .filter { $0.folderTitle == nil && $0.senderName != nil }
        let ids = waiting.map { $0.shareId.hex }
        // Forget the ones that are gone, so the list cannot grow.
        var announced = Set(UserDefaults.standard.stringArray(forKey: Self.announcedKey) ?? []).intersection(ids)
        defer { UserDefaults.standard.set(Array(announced), forKey: Self.announcedKey) }
        let wanted = (try? sharely.callNow { try $0.noticeChoices().files }) ?? true
        for entry in waiting where !isStopped {
            let sender = entry.senderName ?? ""
            if AppSettings.receiveByItself || fromChats.contains(entry.shareId), let file = try receive(entry) {
                let notice = Notice(kind: .file, chat: nil, title: file, text: "From \(sender)")
                _ = try? sharely.callNow { try $0.note(notice: notice) }
                if wanted {
                    Notices.show(id: entry.shareId.hex, title: "Received \(file) from \(sender)", text: "It is in the Files app, in the folder Sharely.")
                }
            } else if !announced.contains(entry.shareId.hex) {
                announced.insert(entry.shareId.hex)
                guard wanted else { continue }
                Notices.show(
                    id: entry.shareId.hex, title: "\(sender) sent you a file",
                    text: "\(entry.fileName.map { "\($0), " } ?? "")\(formatBytes(entry.sizeBytes)). It waits in your inbox."
                )
            }
        }
    }

    /// The received file's name, or nil if it could not be received: then it is only
    /// announced.
    private func receive(_ entry: MailboxEntry) throws -> String? {
        let watch = TransferWatch(listener: nil)
        lock.lock()
        let mayStart = !stopped
        if mayStart { self.watch = watch }
        lock.unlock()
        defer {
            lock.lock()
            self.watch = nil
            lock.unlock()
        }
        guard mayStart else { throw SharelyError.Cancelled("stopped") }
        do {
            let summary = try Sharely.shared.callNow {
                try $0.receiveFromMailbox(
                    shareId: entry.shareId, outputDirectory: Sharely.directory("received").path, watch: watch
                )
            }
            Sharely.showInFiles(summary.path)
            return URL(fileURLWithPath: summary.path).lastPathComponent
        } catch let error as SharelyError {
            // Out of time or offline: the next run goes on, so say nothing yet.
            switch error {
            case .Cancelled, .Network: throw error
            default: return nil
            }
        }
    }

    private var isStopped: Bool {
        lock.lock()
        defer { lock.unlock() }
        return stopped
    }
}

/// Messages on the lock screen, if the user allows them.
enum Notices {
    /// `about` is the chat it is about, or "people": where a tap on it leads.
    static func show(id: String, title: String, text: String, about: String? = nil) {
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = text
        content.sound = .default
        if let about { content.userInfo = ["about": about] }
        // Showing the same id again replaces the earlier notice.
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
    }

    static func remove(id: String) {
        UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: [id])
    }

    /// Ask once; later the answer can be changed only in iOS's Settings.
    static func ask() async -> Bool {
        (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])) ?? false
    }

    static func allowed() async -> Bool {
        await UNUserNotificationCenter.current().notificationSettings().authorizationStatus == .authorized
    }
}

/// Lets a transfer go on for the while iOS allows (about half a minute) after the user
/// leaves the app, and stops it in good order when that ends.
@MainActor
final class ExtraTime {
    private var task: UIBackgroundTaskIdentifier = .invalid

    init(_ expired: @escaping @MainActor () -> Void) {
        task = UIApplication.shared.beginBackgroundTask(withName: "transfer") { [weak self] in
            MainActor.assumeIsolated {
                expired()
                self?.end()
            }
        }
    }

    func end() {
        guard task != .invalid else { return }
        UIApplication.shared.endBackgroundTask(task)
        task = .invalid
    }
}
