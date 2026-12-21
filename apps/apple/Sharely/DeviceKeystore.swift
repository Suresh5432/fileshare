import CryptoKit
import Foundation
import Security

/// Seals the device's key seed with AES-256-GCM under a key kept in the Keychain
/// (ADR 0003). The key is readable only on this device after its first unlock
/// since boot, and is neither synced to iCloud nor moved to a new phone by a
/// backup, so a copied database cannot be opened elsewhere.
///
/// Sealed form: a version byte, then CryptoKit's combined nonce, ciphertext and tag.
final class DeviceKeystore: KeyStore, @unchecked Sendable {
    private static let service = "dev.sharely.device-seed"
    private static let account = "seal-key"
    private static let version: UInt8 = 1
    private let lock = NSLock()

    func seal(plaintext: Data) throws -> Data {
        try guarded("seal the device key") {
            let box = try AES.GCM.seal(plaintext, using: try key(create: true))
            guard let combined = box.combined else { throw AppError("no sealed form") }
            return Data([Self.version]) + combined
        }
    }

    func unseal(sealed: Data) throws -> Data {
        try guarded("unseal the device key") {
            guard sealed.count > 1, sealed.first == Self.version else { throw AppError("unknown sealed format") }
            let box = try AES.GCM.SealedBox(combined: sealed.dropFirst())
            return try AES.GCM.open(box, using: try key(create: false))
        }
    }

    /// The Keychain key, made on first use.
    private func key(create: Bool) throws -> SymmetricKey {
        lock.lock()
        defer { lock.unlock() }
        var item: CFTypeRef?
        let status = SecItemCopyMatching(Self.query([
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]) as CFDictionary, &item)
        if status == errSecSuccess, let data = item as? Data, data.count == 32 {
            return SymmetricKey(data: data)
        }
        guard status == errSecItemNotFound else { throw AppError("the Keychain refused (status \(status))") }
        guard create else { throw AppError("its Keychain key is gone; this device's keys cannot be recovered") }
        let key = SymmetricKey(size: .bits256)
        let data = key.withUnsafeBytes { Data($0) }
        let added = SecItemAdd(Self.query([
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]) as CFDictionary, nil)
        guard added == errSecSuccess else { throw AppError("the Keychain refused (status \(added))") }
        return key
    }

    static func forget() {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrSynchronizable as String: false,
        ]
        SecItemDelete(query as CFDictionary)
    }

    private static func query(_ extra: [String: Any]) -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecAttrSynchronizable as String: false,
        ]
        query.merge(extra) { _, new in new }
        return query
    }

    /// The core only understands its own error type from a callback.
    private func guarded(_ what: String, _ work: () throws -> Data) throws -> Data {
        do {
            return try work()
        } catch let error as SharelyError {
            throw error
        } catch {
            throw SharelyError.Operation("Could not \(what): \(error.localizedDescription)")
        }
    }
}
