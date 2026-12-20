import Foundation
import UIKit

/// Mailbox chunk uploads that go on while the app is suspended or closed, through
/// a background `URLSession`. The client stages each encrypted chunk as a file and
/// hands it over with a signed URL; iOS uploads it and wakes the app to report the
/// result, which goes back to the client with `backgroundUploadFinished`.
final class BackgroundUploads: NSObject, BackgroundUploader, URLSessionTaskDelegate, @unchecked Sendable {
    static let shared = BackgroundUploads()
    static let identifier = "dev.sharely.mailbox-uploads"

    private var session: URLSession!
    private let lock = NSLock()
    /// The upload for each chunk ("share hex/index"), so queuing a chunk again
    /// replaces the earlier upload instead of sending it twice.
    private var tasks: [String: URLSessionTask] = [:]
    /// Uploads that were replaced or cancelled on purpose; their end is not reported.
    private var superseded = Set<Int>()
    /// Set when iOS launched the app for this session's events; called once they
    /// are handled, so iOS can suspend the app again.
    private var eventsHandled: (() -> Void)?
    /// The session finished its events before the app delegate handed over its
    /// completion handler.
    private var eventsDone = false

    override private init() {
        super.init()
        let configuration = URLSessionConfiguration.background(withIdentifier: Self.identifier)
        configuration.sessionSendsLaunchEvents = true
        configuration.isDiscretionary = false
        // One serial queue: reports reach the client in order, and every report
        // of a wake-up is made before `urlSessionDidFinishEvents`.
        let queue = OperationQueue()
        queue.maxConcurrentOperationCount = 1
        session = URLSession(configuration: configuration, delegate: self, delegateQueue: queue)
        // Uploads still running from an earlier launch.
        session.getAllTasks { [weak self] running in
            guard let self else { return }
            // A chunk queued again since launch replaces its earlier upload.
            let stale: [URLSessionTask] = self.locked {
                var stale: [URLSessionTask] = []
                for task in running {
                    guard let key = task.taskDescription else { continue }
                    if let current = self.tasks[key], current !== task {
                        self.superseded.insert(task.taskIdentifier)
                        stale.append(task)
                    } else {
                        self.tasks[key] = task
                    }
                }
                return stale
            }
            stale.forEach { $0.cancel() }
        }
    }

    /// Called from the app delegate when iOS wakes the app for this session.
    func handleEvents(_ completion: @escaping () -> Void) {
        let done: Bool = locked {
            if eventsDone {
                eventsDone = false
                return true
            }
            eventsHandled = completion
            return false
        }
        if done { DispatchQueue.main.async(execute: completion) }
    }

    func enqueue(shareId: Data, chunkIndex: UInt32, stagedPath: String, url: String) throws {
        guard let target = URL(string: url) else { throw SharelyError.Operation("the upload address is not a URL") }
        var request = URLRequest(url: target)
        request.httpMethod = "PUT"
        request.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
        let task = session.uploadTask(with: request, fromFile: URL(fileURLWithPath: stagedPath))
        let key = Self.key(shareId, chunkIndex)
        task.taskDescription = key
        let earlier: URLSessionTask? = locked {
            let earlier = tasks.updateValue(task, forKey: key)
            if let earlier { superseded.insert(earlier.taskIdentifier) }
            return earlier
        }
        earlier?.cancel()
        task.resume()
    }

    /// Stop the uploads of a send that was cancelled.
    func cancel(shareId: Data) {
        let prefix = Self.hex(shareId) + "/"
        let cancelled: [URLSessionTask] = locked {
            let matching = tasks.filter { $0.key.hasPrefix(prefix) }
            for (key, task) in matching {
                tasks[key] = nil
                superseded.insert(task.taskIdentifier)
            }
            return Array(matching.values)
        }
        cancelled.forEach { $0.cancel() }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        guard let key = task.taskDescription, let parsed = Self.parse(key) else { return }
        let (shareId, index) = parsed
        let report: Bool = locked {
            if tasks[key] === task { tasks[key] = nil }
            return superseded.remove(task.taskIdentifier) == nil
        }
        guard report else { return }
        // 0 when no response arrived; the client keeps the chunk for the next resume.
        let status = (task.response as? HTTPURLResponse)?.statusCode ?? 0
        // Made here, before the wake-up ends; a send cancelled meanwhile is unknown
        // to the client, which refuses the report, and that is fine.
        _ = try? Sharely.shared.callNow {
            try $0.backgroundUploadFinished(shareId: shareId, chunkIndex: index, httpStatus: UInt16(clamping: status))
        }
    }

    func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
        let completion: (() -> Void)? = locked {
            defer { eventsHandled = nil }
            if eventsHandled == nil { eventsDone = true }
            return eventsHandled
        }
        if let completion { DispatchQueue.main.async(execute: completion) }
    }

    private func locked<T>(_ body: () -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body()
    }

    private static func key(_ shareId: Data, _ index: UInt32) -> String { "\(hex(shareId))/\(index)" }

    private static func hex(_ data: Data) -> String { data.map { String(format: "%02x", $0) }.joined() }

    private static func parse(_ key: String) -> (Data, UInt32)? {
        let parts = key.split(separator: "/")
        guard parts.count == 2, let index = UInt32(parts[1]), parts[0].count % 2 == 0 else { return nil }
        var bytes = Data()
        var rest = Substring(parts[0])
        while !rest.isEmpty {
            guard let byte = UInt8(rest.prefix(2), radix: 16) else { return nil }
            bytes.append(byte)
            rest = rest.dropFirst(2)
        }
        return (bytes, index)
    }
}

/// Hands iOS's background-session wake-ups to `BackgroundUploads`.
final class AppDelegate: NSObject, UIApplicationDelegate {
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
