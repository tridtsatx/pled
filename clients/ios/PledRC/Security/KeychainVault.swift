import CryptoKit
import Foundation
import Security

/// Keychain-backed AES-256-GCM implementation of the UniFFI `KeyVault` protocol.
///
/// Stores a single 256-bit symmetric master key inside the iOS Keychain using
/// `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` (non-syncing, device-bound).
/// Sealed payloads use CryptoKit's combined representation:
/// `12-byte nonce || ciphertext || 16-byte authentication tag`.
public final class KeychainVault: KeyVault, @unchecked Sendable {
    private let service: String
    private let account: String
    private let lock = NSLock()
    private var cachedKey: SymmetricKey?

    public init(
        service: String = "app.pled.rc.vault",
        account: String = "identity-master-key-v1"
    ) {
        self.service = service
        self.account = account
    }

    public func seal(plain: Data) throws -> Data {
        let key = try loadOrCreateMasterKey()
        do {
            let sealedBox = try AES.GCM.seal(plain, using: key)
            guard let combined = sealedBox.combined else {
                throw RcError.Vault(reason: "AES-GCM failed to produce combined ciphertext")
            }
            return combined
        } catch let error as RcError {
            throw error
        } catch {
            throw RcError.Vault(reason: "failed to seal secret: \(error.localizedDescription)")
        }
    }

    public func unseal(cipher: Data) throws -> Data {
        let key = try loadOrCreateMasterKey()
        do {
            let sealedBox = try AES.GCM.SealedBox(combined: cipher)
            return try AES.GCM.open(sealedBox, using: key)
        } catch let error as RcError {
            throw error
        } catch {
            throw RcError.Vault(reason: "failed to unseal secret: \(error.localizedDescription)")
        }
    }

    private func loadOrCreateMasterKey() throws -> SymmetricKey {
        lock.lock()
        defer { lock.unlock() }

        if let cachedKey {
            return cachedKey
        }

        if let existing = try readKeyFromKeychain() {
            let key = SymmetricKey(data: existing)
            cachedKey = key
            return key
        }

        let newKey = SymmetricKey(size: .bits256)
        let rawKeyData = newKey.withUnsafeBytes { Data($0) }

        do {
            try writeKeyToKeychain(rawKeyData)
            cachedKey = newKey
            return newKey
        } catch KeychainStatusError.duplicateItem {
            // Another instance/thread created the key concurrently; read the winning key.
            guard let existing = try readKeyFromKeychain() else {
                throw RcError.Vault(reason: "keychain reported duplicate key but item could not be read")
            }
            let key = SymmetricKey(data: existing)
            cachedKey = key
            return key
        } catch {
            throw RcError.Vault(reason: "failed to persist master key: \(error.localizedDescription)")
        }
    }

    private func baseQuery() -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }

    private func readKeyFromKeychain() throws -> Data? {
        var query = baseQuery()
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne

        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)

        switch status {
        case errSecSuccess:
            guard let data = result as? Data, data.count == 32 else {
                throw RcError.Vault(reason: "stored master key has unexpected length")
            }
            return data
        case errSecItemNotFound:
            return nil
        default:
            throw RcError.Vault(reason: "keychain read failed (OSStatus \(status))")
        }
    }

    private func writeKeyToKeychain(_ keyData: Data) throws {
        var attributes = baseQuery()
        attributes[kSecValueData as String] = keyData
        attributes[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly

        let status = SecItemAdd(attributes as CFDictionary, nil)
        switch status {
        case errSecSuccess:
            return
        case errSecDuplicateItem:
            throw KeychainStatusError.duplicateItem
        default:
            throw RcError.Vault(reason: "keychain write failed (OSStatus \(status))")
        }
    }

    private enum KeychainStatusError: Error {
        case duplicateItem
    }
}
