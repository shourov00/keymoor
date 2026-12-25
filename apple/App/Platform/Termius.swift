#if os(macOS) && DIRECT
import Foundation
import Security

enum Termius {
    static let folder = URL.applicationSupportDirectory.appending(path: "Termius/IndexedDB/file__0.indexeddb.leveldb").path

    /// The key to the data, from Termius's own Keychain entry. macOS asks the user before it hands it over.
    static func localKey() throws -> String {
        guard FileManager.default.fileExists(atPath: folder) else { throw Problem.notInstalled }
        let query: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: "Termius", kSecAttrAccount: "localKey", kSecReturnData: true]
        var out: CFTypeRef?
        switch SecItemCopyMatching(query as CFDictionary, &out) {
        case errSecSuccess:
            guard let key = (out as? Data).flatMap({ String(data: $0, encoding: .utf8) }) else { throw Problem.noKey }
            return key
        case errSecItemNotFound: throw Problem.noKey
        case errSecUserCanceled, errSecAuthFailed: throw Problem.refused
        case let e: throw NSError(domain: NSOSStatusErrorDomain, code: Int(e))
        }
    }

    enum Problem: LocalizedError {
        case notInstalled, noKey, refused
        var errorDescription: String? {
            switch self {
            case .notInstalled: "There is no data of Termius on this Mac. Install Termius from its website, sign in, wait until your hosts appear, and try again."
            case .noKey: "The key to Termius's data is not in your Keychain. Open Termius once and try again."
            case .refused: "Without your permission in the Keychain, Termius's data cannot be read."
            }
        }
    }
}
#endif
