import CoreKit
import Foundation

@MainActor
public protocol PlatformServices: AnyObject {
    /// `shared` items follow the user through iCloud Keychain; others never leave this device.
    func readSecret(_ name: String, shared: Bool) -> Data?
    func writeSecret(_ name: String, _ value: Data?, shared: Bool)
    var clipboard: String? { get set }
    func open(_ url: URL)
    func notify(title: String, body: String, sessionId: UUID?)
    func confirmIdentity(reason: String) async -> Bool
    var deviceName: String { get }
}

/// Calls from the core that only the system can answer. Set up before the database opens.
public protocol DeviceKeys: Sendable {
    func signWithEnclave(tag: String, reason: String, data: Data) async throws -> Data
    func signWithSecurityKey(_ request: SecurityKeyRequest) async throws -> SecurityKeySignature
}

final class PlatformBridge: Platform, @unchecked Sendable {
    let keys: DeviceKeys
    private let lock = NSLock()
    private var waiting = Set<ItemKind>()
    private var handler: (@MainActor (Set<ItemKind>) -> Void)?

    init(keys: DeviceKeys) { self.keys = keys }
    func onChange(_ f: @escaping @MainActor (Set<ItemKind>) -> Void) { lock.withLock { handler = f } }

    func dataChanged(kinds: [ItemKind]) {
        // Changes in quick succession become one refresh.
        let first = lock.withLock {
            defer { waiting.formUnion(kinds) }
            return waiting.isEmpty
        }
        guard first else { return }
        Task { @MainActor in
            let (kinds, f) = self.lock.withLock {
                defer { self.waiting = [] }
                return (self.waiting, self.handler)
            }
            f?(kinds)
        }
    }
    func signWithEnclave(tag: String, reason: String, data: Data) async throws -> Data {
        try await keys.signWithEnclave(tag: tag, reason: reason, data: data)
    }
    func signWithSecurityKey(request: SecurityKeyRequest) async throws -> SecurityKeySignature {
        try await keys.signWithSecurityKey(request)
    }
}
