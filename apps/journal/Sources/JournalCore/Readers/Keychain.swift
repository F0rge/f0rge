import Foundation
import Security

/// API keys in the login Keychain as generic passwords: one item per provider account under one service.
/// Keys are only ever read into memory for the request that needs them; they are never logged or written elsewhere.
public struct Keychain: Sendable {
    public static let defaultService = "com.f0rge.journal"
    public static let openRouter = "openrouter"
    public static let anthropic = "anthropic"

    public var service: String

    public init(service: String = Keychain.defaultService) {
        self.service = service
    }

    /// Stores `secret` for `account`, replacing any previous value. Surrounding whitespace (from pasting) is trimmed.
    public func save(_ secret: String, account: String) throws {
        let value = secret.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !value.isEmpty else { throw KeychainError(status: errSecParam) }
        try delete(account: account)
        var item = query(account)
        item[kSecValueData] = Data(value.utf8)
        item[kSecAttrAccessible] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let status = SecItemAdd(item as CFDictionary, nil)
        guard status == errSecSuccess else { throw KeychainError(status: status) }
    }

    /// The secret for `account`, or nil when none is stored.
    public func read(account: String) throws -> String? {
        var q = query(account)
        q[kSecReturnData] = true
        q[kSecMatchLimit] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(q as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else { throw KeychainError(status: status) }
        return String(data: data, encoding: .utf8)
    }

    /// Removes the secret for `account`; succeeds when there is none.
    public func delete(account: String) throws {
        let status = SecItemDelete(query(account) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw KeychainError(status: status) }
    }

    private func query(_ account: String) -> [CFString: Any] {
        [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: account]
    }
}

/// A Keychain call failed. Carries only the OSStatus, never the secret.
public struct KeychainError: Error, Sendable, Equatable, LocalizedError {
    public let status: OSStatus
    public var errorDescription: String? {
        (SecCopyErrorMessageString(status, nil) as String?) ?? "Keychain error \(status)"
    }
}
