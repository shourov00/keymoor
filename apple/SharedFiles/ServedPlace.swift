import AppLogic
import FileProvider
import Foundation
import Security

/// Where the small vault with the shown hosts lies, and its key. The key has a Keychain group of its own,
/// so that the other program cannot read the app's secrets.
enum ServedPlace {
    private static func text(_ key: String) -> String? { Bundle.main.object(forInfoDictionaryKey: key) as? String }
    static var folder: URL? {
        text("AppGroup").flatMap { FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: $0) }?.appending(path: "Served")
    }
    static func ids(_ host: String) -> URL? { folder?.appending(path: host + ".ids") }

    static func key(create: Bool) throws -> Data? {
        let q: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword, kSecAttrService: "files", kSecAttrAccount: "served", kSecUseDataProtectionKeychain: true,
            kSecAttrAccessGroup: text("AppKeychainGroup") ?? "",
        ]
        var out: CFTypeRef?
        switch SecItemCopyMatching(q.merging([kSecReturnData: true]) { $1 } as CFDictionary, &out) {
        case errSecSuccess: return out as? Data
        case errSecItemNotFound: break
        case let e: throw NSError(domain: NSOSStatusErrorDomain, code: Int(e))
        }
        guard create else { return nil }
        var k = Data(count: 32)
        var e = k.withUnsafeMutableBytes { SecRandomCopyBytes(kSecRandomDefault, 32, $0.baseAddress!) }
        if e == errSecSuccess { e = SecItemAdd(q.merging([kSecValueData: k, kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly]) { $1 } as CFDictionary, nil) }
        guard e == errSecSuccess else { throw NSError(domain: NSOSStatusErrorDomain, code: Int(e)) }
        return k
    }
}
