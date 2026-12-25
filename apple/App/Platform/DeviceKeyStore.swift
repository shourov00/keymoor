import AppLogic
import CryptoKit
import Foundation
import LocalAuthentication
import Security

enum EnclaveKeys {
    static var isAvailable: Bool { SecureEnclave.isAvailable }

    static func make(label: String, biometrics: Bool, comment: String) throws -> SshKey {
        var flags: SecAccessControlCreateFlags = .privateKeyUsage
        if biometrics { flags.insert(.userPresence) }
        var error: Unmanaged<CFError>?
        guard let access = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, flags, &error) else { throw error!.takeRetainedValue() as Error }
        let key = try SecureEnclave.P256.Signing.PrivateKey(accessControl: access)
        let tag = "enclave-" + UUID().uuidString
        // The stored form is encrypted by the Enclave and useless anywhere else.
        try Keychain.write(tag, key.dataRepresentation)
        var k = blankKey()
        k.label = label
        k.algorithm = "ecdsa-sha2-nistp256"
        k.publicKey = try enclavePublicKey(point: key.publicKey.x963Representation, comment: comment)
        k.storage = .secureEnclave
        k.enclaveTag = tag
        k.requireBiometrics = biometrics
        return k
    }
    static func sign(tag: String, reason: String, data: Data) throws -> Data {
        guard let stored = try Keychain.read(tag) else { throw PlatformError.Failed(message: "this key belongs to another device") }
        let context = LAContext()
        context.localizedReason = reason
        // One confirmation covers the hops of a connection.
        context.touchIDAuthenticationAllowableReuseDuration = 10
        do {
            return try SecureEnclave.P256.Signing.PrivateKey(dataRepresentation: stored, authenticationContext: context).signature(for: data).derRepresentation
        } catch let e as LAError where e.code == .userCancel || e.code == .appCancel || e.code == .systemCancel {
            throw PlatformError.Cancelled
        }
    }
    static func remove(_ tag: String) { try? Keychain.write(tag, nil) }
}

struct SystemKeys: DeviceKeys {
    func signWithEnclave(tag: String, reason: String, data: Data) async throws -> Data {
        // Waits for Touch ID, so it must not block the main thread.
        try await Task.detached { try EnclaveKeys.sign(tag: tag, reason: reason, data: data) }.value
    }
    func signWithSecurityKey(_ request: SecurityKeyRequest) async throws -> SecurityKeySignature {
        #if os(macOS)
        try await SecurityKeys.shared.sign(request)
        #else
        throw PlatformError.Failed(message: "iPadOS does not let apps use security keys for SSH. Use this key on a Mac.")
        #endif
    }
}
