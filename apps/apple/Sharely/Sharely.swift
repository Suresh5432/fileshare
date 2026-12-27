import Foundation
import Security
import StoreKit
import SwiftUI
import UIKit

/// Chunk size for uploads; well under the server's 16 MiB chunk limit.
let chunkSize: UInt32 = 1_048_576

struct AppError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

/// The app's one client. Every call into it blocks, so go through `call`, which
/// runs it off the main thread. The server address is kept in user defaults.
final class Sharely: @unchecked Sendable {
    static let shared = Sharely()

    private let client: SharelyClient?
    let openError: String?

    private init() {
        do {
            // The device key seed is sealed with a Keychain key; an install from
            // before this is sealed on its first start.
            let client = try SharelyClient.withKeystore(
                databasePath: Sharely.directory("").appendingPathComponent("sharely.sqlite").path,
                deviceName: UIDevice.current.name,
                keystore: DeviceKeystore()
            )
            if let url = Sharely.savedOrDefaultServer {
                try? client.connectServer(serverUrl: url)
            }
            // Mailbox sends upload through a background URLSession.
            try? client.setBackgroundUploader(uploader: BackgroundUploads.shared)
            self.client = client
            openError = nil
        } catch {
            client = nil
            openError = describe(error)
        }
    }

    private static let serverKey = "sharely.server-url"

    /// The saved server, or the one this build was made for: the
    /// `SHARELY_DEFAULT_SERVER` build setting, empty in a development build.
    private static var savedOrDefaultServer: String? {
        if let saved = UserDefaults.standard.string(forKey: serverKey) { return saved }
        let built = Bundle.main.object(forInfoDictionaryKey: "SharelyDefaultServer") as? String
        return built.flatMap { $0.isEmpty ? nil : $0 }
    }

    var serverUrl: String? { Sharely.savedOrDefaultServer }

    /// Check and save the server address. Plain http works only for localhost.
    func connect(_ url: String) async throws {
        let trimmed = url.trimmingCharacters(in: .whitespacesAndNewlines)
        try await call { try $0.connectServer(serverUrl: trimmed) }
        UserDefaults.standard.set(trimmed, forKey: Sharely.serverKey)
        await Push.register()
    }

    /// Erase this device's Sharely data and keys so the app starts as a new device.
    /// Only for when the keys cannot be unlocked: nothing here can be recovered.
    static func eraseThisDevice() {
        let fileManager = FileManager.default
        let support = fileManager.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
        let caches = fileManager.urls(for: .cachesDirectory, in: .userDomainMask).first
        let temp = fileManager.temporaryDirectory
        for base in [support, caches, temp].compactMap({ $0 }) {
            if let items = try? fileManager.contentsOfDirectory(at: base, includingPropertiesForKeys: nil) {
                for item in items {
                    try? fileManager.removeItem(at: item)
                }
            }
        }
        if let shared = SharedFolder.url { try? fileManager.removeItem(at: shared) }
        DeviceKeystore.forget()
        if let bundleId = Bundle.main.bundleIdentifier {
            UserDefaults.standard.removePersistentDomain(forName: bundleId)
        }
        UserDefaults.standard.synchronize()
    }

    /// Call the client on this thread, for callers already off the main thread
    /// that must finish before they return, such as a background-session report.
    func callNow<T>(_ work: (SharelyClient) throws -> T) throws -> T {
        guard let client else { throw AppError(openError ?? "Sharely could not open its database.") }
        return try work(client)
    }

    func call<T>(_ work: @escaping (SharelyClient) throws -> T) async throws -> T {
        guard let client else { throw AppError(openError ?? "Sharely could not open its database.") }
        return try await Task.detached(priority: .userInitiated) { try work(client) }.value
    }

    /// A call that waits long, on a thread that nothing else waits for.
    func wait<T>(_ work: @escaping (SharelyClient) throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async {
                done.resume(with: Result { try self.callNow(work) })
            }
        }
    }

    /// Put a copy of a received file where the Files app shows it: On My iPhone, Sharely. It
    /// takes no more room until one of the two is changed. False if that failed; the app has
    /// the file all the same.
    @discardableResult
    static func showInFiles(_ path: String) -> Bool {
        let source = URL(fileURLWithPath: path)
        let folder = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        let stem = source.deletingPathExtension().lastPathComponent
        let ending = source.pathExtension.isEmpty ? "" : ".\(source.pathExtension)"
        var target = folder.appendingPathComponent(source.lastPathComponent)
        var number = 2
        while FileManager.default.fileExists(atPath: target.path) {
            target = folder.appendingPathComponent("\(stem) \(number)\(ending)")
            number += 1
        }
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try FileManager.default.copyItem(at: source, to: target)
        } catch {
            return false
        }
        // As the app's own copy, it stays out of backups.
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? target.setResourceValues(values)
        return true
    }

    /// A folder in Application Support, created and kept out of backups.
    static func directory(_ name: String) -> URL {
        var url = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        if !name.isEmpty { url.appendPathComponent(name, isDirectory: true) }
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? url.setResourceValues(values)
        return url
    }

    /// Copy a file the user picked into a temporary folder of its own, keeping its
    /// name, so the core can read it as a path. Remove the folder when done.
    static func copyPicked(_ url: URL) throws -> URL {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let target = folder.appendingPathComponent(url.lastPathComponent.isEmpty ? "shared-file" : url.lastPathComponent)
        do {
            try FileManager.default.copyItem(at: url, to: target)
        } catch {
            try? FileManager.default.removeItem(at: folder)
            throw error
        }
        return target
    }
}

/// A message for the user from a failed call.
func describe(_ error: Error) -> String {
    if let error = error as? SharelyError {
        switch error {
        case .Network(let message): return "Could not reach the server: \(message)"
        case .StaleAccountChain: return "This device's account list is out of date. Refresh the account and try again."
        case .Operation(let message): return message
        case .LimitReached(let message): return message
        case .Cancelled: return "Cancelled. What already arrived is kept, so receiving the same share again continues from there."
        }
    }
    return error.localizedDescription
}

func randomBytes(_ count: Int) -> Data {
    var data = Data(count: count)
    _ = data.withUnsafeMutableBytes { SecRandomCopyBytes(kSecRandomDefault, count, $0.baseAddress!) }
    return data
}

extension Data {
    var hex: String { map { String(format: "%02x", $0) }.joined() }

    init?(hex: String) {
        let text = hex.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard text.count % 2 == 0, text.allSatisfy({ $0.isHexDigit }) else { return nil }
        var bytes = [UInt8]()
        var index = text.startIndex
        while index < text.endIndex {
            let next = text.index(index, offsetBy: 2)
            guard let byte = UInt8(text[index..<next], radix: 16) else { return nil }
            bytes.append(byte)
            index = next
        }
        self.init(bytes)
    }
}

func formatBytes(_ bytes: UInt64) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .file)
}

/// Whether a screen is busy, and the last outcome to show.
@MainActor
final class ActionState: ObservableObject {
    @Published var busy = false
    @Published var message: String?
    @Published var isError = false
    /// The message is the result of a finished action, not a hint.
    @Published var isSuccess = false
    /// Counts outcomes, so the same message twice still replays its mark.
    @Published var outcome = 0
    /// How far the running receive is, from 0 to 1, once it is known.
    @Published var progress: Double?
    /// The running receive, while it can be cancelled.
    @Published var watch: TransferWatch?
    private var extraTime: ExtraTime?
    /// What to say if the user cancels, when it is not a receive that can go on later.
    private var cancelled: String?

    /// A watch for a transfer started from this screen: it shows a receive's
    /// progress here and lets the status line cancel the transfer.
    func watchTransfer(_ verb: String, cancelled: String? = nil) -> TransferWatch {
        self.cancelled = cancelled
        let watch = TransferWatch(listener: ProgressForwarder(state: self, verb: verb))
        self.watch = watch
        extraTime = ExtraTime { watch.cancel() }
        progress = nil
        return watch
    }

    func show(_ text: String?, error: Bool = false, success: Bool = false) {
        message = text
        isError = error
        isSuccess = success && text != nil
        if error || isSuccess { outcome += 1 }
    }

    /// Run `body` unless already busy. Its result, if any, becomes the status line;
    /// a failure is shown as an error.
    func perform(_ working: String, _ body: @escaping @MainActor () async throws -> String?) {
        guard !busy else { return }
        busy = true
        show(working)
        Task {
            do {
                show(try await body(), success: true)
            } catch {
                // A cancel the user asked for is not a failure.
                if let sharelyError = error as? SharelyError, case .Cancelled = sharelyError {
                    show(cancelled ?? describe(error))
                } else {
                    show(describe(error), error: true)
                }
            }
            watch = nil
            cancelled = nil
            extraTime?.end()
            extraTime = nil
            progress = nil
            busy = false
        }
    }
}

struct StatusLine: View {
    @ObservedObject var state: ActionState

    var body: some View {
        if state.busy {
            if let progress = state.progress {
                ProgressView(value: progress)
            } else {
                ProgressView()
            }
        }
        if state.busy, let watch = state.watch {
            Button("Cancel transfer", role: .cancel) {
                watch.cancel()
                state.show("Cancelling…")
            }
        }
        if let message = state.message {
            HStack(spacing: 8) {
                if !state.busy && (state.isSuccess || state.isError) {
                    OutcomeMark(isError: state.isError).id(state.outcome)
                }
                Text(message)
                    .font(.footnote)
                    .foregroundStyle(state.isError ? Color.red : Color.secondary)
            }
        }
    }
}

/// Colour only for the answer. Done: the circle closes and the tick draws itself.
/// Failed: a red "!" stands up.
struct OutcomeMark: View {
    let isError: Bool
    @State private var ring: CGFloat = 0
    @State private var tick: CGFloat = 0
    @State private var stand = false

    var body: some View {
        ZStack {
            if isError {
                Image(systemName: "exclamationmark.circle.fill")
                    .resizable()
                    .foregroundStyle(Color.red)
                    .scaleEffect(stand ? 1 : 0.4, anchor: .bottom)
                    .rotationEffect(.degrees(stand ? 0 : -25), anchor: .bottom)
                    .opacity(stand ? 1 : 0)
            } else {
                Circle()
                    .trim(from: 0, to: ring)
                    .stroke(Color.green, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                CheckmarkShape()
                    .trim(from: 0, to: tick)
                    .stroke(Color.green, style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
            }
        }
        .frame(width: 18, height: 18)
        .accessibilityHidden(true)
        .onAppear {
            if isError {
                withAnimation(.spring(response: 0.35, dampingFraction: 0.55)) { stand = true }
            } else {
                withAnimation(.easeOut(duration: 0.35)) { ring = 1 }
                withAnimation(.easeOut(duration: 0.3).delay(0.3)) { tick = 1 }
            }
        }
    }
}

struct CheckmarkShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: rect.width * 0.28, y: rect.height * 0.52))
        path.addLine(to: CGPoint(x: rect.width * 0.44, y: rect.height * 0.68))
        path.addLine(to: CGPoint(x: rect.width * 0.74, y: rect.height * 0.36))
        return path
    }
}

/// A button whose label turns into a spinner while the work it started runs.
struct ActionButton: View {
    let title: String
    @ObservedObject var state: ActionState
    let action: () -> Void
    @State private var started = false

    init(_ title: String, state: ActionState, action: @escaping () -> Void) {
        self.title = title
        _state = ObservedObject(wrappedValue: state)
        self.action = action
    }

    private var working: Bool { started && state.busy }

    var body: some View {
        Button {
            action()
            // Only a tap that started the screen's work turns into progress.
            started = state.busy
        } label: {
            HStack(spacing: 10) {
                if working {
                    ProgressView().transition(.scale.combined(with: .opacity))
                }
                Text(title).opacity(working ? 0.6 : 1)
            }
            .animation(.spring(response: 0.35, dampingFraction: 0.8), value: working)
        }
        .onChange(of: state.busy) { busy in
            if !busy { started = false }
        }
    }
}

/// Passes a receive's progress to the screen that started it.
private final class ProgressForwarder: TransferListener, @unchecked Sendable {
    private weak var state: ActionState?
    private let verb: String

    init(state: ActionState, verb: String) {
        self.state = state
        self.verb = verb
    }

    func progress(progress: TransferProgress) {
        let fraction = progress.fraction
        let text = "\(verb): \(formatBytes(progress.bytesDone)) of \(formatBytes(progress.totalBytes))"
        Task { @MainActor [weak state] in
            guard let state, state.busy else { return }
            state.progress = fraction
            state.message = text
        }
    }
}

/// App Store subscriptions. StoreKit runs the purchase sheet; every transaction
/// it reports, whenever it arrives, goes to the server, which checks Apple's
/// signature and grants the plan. A transaction is finished only once the
/// server has it, so StoreKit delivers it again if the server could not be
/// reached.
final class StorePurchases: @unchecked Sendable {
    static let shared = StorePurchases()
    private var listener: Task<Void, Never>?

    /// Listen for transactions that arrive outside a purchase sheet: renewals,
    /// approved Ask to Buy requests, purchases on another device. Also send any
    /// transaction left unfinished last time.
    func start() {
        guard listener == nil else { return }
        listener = Task.detached(priority: .background) {
            for await result in StoreKit.Transaction.unfinished {
                await StorePurchases.shared.deliver(result)
            }
            for await result in StoreKit.Transaction.updates {
                await StorePurchases.shared.deliver(result)
            }
        }
    }

    /// Hand a transaction to the server and return the plan it grants; nil if
    /// the server could not take it now.
    @discardableResult
    func deliver(_ result: VerificationResult<StoreKit.Transaction>) async -> EntitlementInfo? {
        guard case .verified(let transaction) = result else { return nil }
        let signed = result.jwsRepresentation
        do {
            let entitlement = try await Sharely.shared.call {
                try $0.submitPurchase(provider: "storekit", token: signed)
            }
            await transaction.finish()
            return entitlement
        } catch {
            return nil
        }
    }
}
