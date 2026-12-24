import Foundation
import MetricKit

/// Crash reports, only while the user has them on. iOS itself records a crash and
/// hands it over at the next launch (MetricKit); it is kept until Sharely's own server
/// takes it. Only the kind of crash and code positions are used: MetricKit's texts
/// about it could quote what the app was working on, so they are left out.
final class CrashReports: NSObject, MXMetricManagerSubscriber, @unchecked Sendable {
    static let shared = CrashReports()
    private static let maxPending = 8
    private static let maxStack = 8192
    private let queue = DispatchQueue(label: "dev.sharely.crash-reports", qos: .utility)

    private struct Report: Codable {
        let version: String
        let message: String
        let stack: String
        let occurredAt: UInt64
    }

    func start() {
        MXMetricManager.shared.add(self)
        queue.async { self.submitPending() }
    }

    /// Reports kept from before the switch moved are dropped, not sent.
    func switched() {
        queue.async { self.pending().forEach { try? FileManager.default.removeItem(at: $0) } }
    }

    func didReceive(_ payloads: [MXDiagnosticPayload]) {
        let reports = payloads.flatMap { payload in
            (payload.crashDiagnostics ?? []).map { Self.report($0, at: payload.timeStampEnd) }
        }
        queue.async {
            guard AppSettings.crashReporting else { return }
            reports.forEach(self.save)
            self.submitPending()
        }
    }

    private static func report(_ crash: MXCrashDiagnostic, at time: Date) -> Report {
        func number(_ value: NSNumber?) -> String { value?.stringValue ?? "?" }
        return Report(
            version: String(crash.applicationVersion.prefix(64)),
            message: "exception \(number(crash.exceptionType)) code \(number(crash.exceptionCode)) signal \(number(crash.signal))",
            stack: CrashStack.text(crash.callStackTree.jsonRepresentation(), limit: maxStack) ?? "no frames",
            // iOS gives the day's period, not the moment.
            occurredAt: UInt64(max(0, time.timeIntervalSince1970))
        )
    }

    private func save(_ report: Report) {
        let name = String(format: "crash-%020llu-%@.json", report.occurredAt, UUID().uuidString)
        guard let data = try? JSONEncoder().encode(report) else { return }
        try? data.write(to: Sharely.directory("crash-reports").appendingPathComponent(name))
        pending().dropLast(Self.maxPending).forEach { try? FileManager.default.removeItem(at: $0) }
    }

    /// Without an account, a server or a network they wait for a later launch.
    private func submitPending() {
        guard AppSettings.crashReporting else { return }
        for file in pending() {
            guard let data = try? Data(contentsOf: file),
                  let report = try? JSONDecoder().decode(Report.self, from: data)
            else {
                try? FileManager.default.removeItem(at: file)
                continue
            }
            let sent: Void? = try? Sharely.shared.callNow {
                try $0.submitCrashReport(
                    app: "ios", version: report.version, message: report.message, stack: report.stack,
                    occurredAt: report.occurredAt
                )
            }
            guard sent != nil else { return }
            try? FileManager.default.removeItem(at: file)
        }
    }

    /// Oldest first.
    private func pending() -> [URL] {
        let all = try? FileManager.default.contentsOfDirectory(
            at: Sharely.directory("crash-reports"), includingPropertiesForKeys: nil
        )
        return (all ?? []).filter { $0.pathExtension == "json" }
            .sorted { $0.lastPathComponent < $1.lastPathComponent }
    }
}
