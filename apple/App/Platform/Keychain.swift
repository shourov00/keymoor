import Foundation
import Security

/// Small secrets. Shared ones follow the user through iCloud Keychain, which Apple cannot read.
enum Keychain {
    private static func query(_ name: String, shared: Bool) -> [CFString: Any] {
        #if DOWNLOAD && os(macOS)
        // The data protection and iCloud keychains refuse an app without a developer's signature.
        return [kSecClass: kSecClassGenericPassword, kSecAttrService: Bundle.main.bundleIdentifier ?? Product.name, kSecAttrAccount: name]
        #else
        return [
            kSecClass: kSecClassGenericPassword, kSecAttrService: "app", kSecAttrAccount: name, kSecUseDataProtectionKeychain: true,
            kSecAttrSynchronizable: shared ? kCFBooleanTrue! : kCFBooleanFalse!,
        ]
        #endif
    }
    static func read(_ name: String, shared: Bool = false) throws -> Data? {
        var q = query(name, shared: shared)
        q[kSecReturnData] = true
        var out: CFTypeRef?
        switch SecItemCopyMatching(q as CFDictionary, &out) {
        case errSecSuccess: return out as? Data
        case errSecItemNotFound: return nil
        case let e: throw NSError(domain: NSOSStatusErrorDomain, code: Int(e))
        }
    }
    static func write(_ name: String, _ value: Data?, shared: Bool = false) throws {
        let q = query(name, shared: shared)
        guard let value else {
            SecItemDelete(q as CFDictionary)
            return
        }
        var e = SecItemUpdate(q as CFDictionary, [kSecValueData: value] as CFDictionary)
        if e == errSecItemNotFound {
            var n = q
            n[kSecValueData] = value
            #if !(DOWNLOAD && os(macOS))
            n[kSecAttrAccessible] = shared ? kSecAttrAccessibleAfterFirstUnlock : kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            #endif
            e = SecItemAdd(n as CFDictionary, nil)
        }
        guard e == errSecSuccess else { throw NSError(domain: NSOSStatusErrorDomain, code: Int(e)) }
    }
    /// The database key, made at the first start. It is never replaced if the Keychain merely fails,
    /// because the stored data would be lost.
    static func databaseKey() throws -> Data {
        if let k = try read("database") { return k }
        var k = Data(count: 32)
        let e = k.withUnsafeMutableBytes { SecRandomCopyBytes(kSecRandomDefault, 32, $0.baseAddress!) }
        guard e == errSecSuccess else { throw NSError(domain: NSOSStatusErrorDomain, code: Int(e)) }
        try write("database", k)
        return k
    }
}
