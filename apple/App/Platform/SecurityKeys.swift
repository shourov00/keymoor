import AppLogic
import Observation

@MainActor @Observable
final class SecurityKeys {
    static let shared = SecurityKeys()
    enum Stage: Equatable { case touch, pin(wrong: Bool) }
    private(set) var stage: Stage?
    @ObservationIgnored private var pinAnswer: CheckedContinuation<String?, Never>?
    @ObservationIgnored private var busy = false

    func answer(pin: String?) {
        pinAnswer?.resume(returning: pin)
        pinAnswer = nil
    }
    private func askPin(wrong: Bool) async throws -> String {
        stage = .pin(wrong: wrong)
        guard let p = await withCheckedContinuation({ pinAnswer = $0 }), !p.isEmpty else { throw PlatformError.Cancelled }
        return p
    }
    /// Touching works for one request at a time.
    private func using<T>(pin needed: Bool, _ work: (String?) async throws -> T) async throws -> T {
        while busy { try await Task.sleep(for: .milliseconds(200)) }
        busy = true
        defer { (busy, stage) = (false, nil) }
        var pin = needed ? try await askPin(wrong: false) : nil
        while true {
            stage = .touch
            do { return try await work(pin) } catch let e as CoreError {
                // The key itself decides in the end whether it wants a PIN.
                if e.text.contains("needs its PIN") { pin = try await askPin(wrong: false) } else if e.text.contains("PIN of the security key is wrong") { pin = try await askPin(wrong: true) } else {
                    throw PlatformError.Failed(message: e.text)
                }
            }
        }
    }
    func sign(_ r: SecurityKeyRequest) async throws -> SecurityKeySignature {
        try await using(pin: r.requirePin) { try await signWithUsbKey(request: r, pin: $0) }
    }
    func make(ed25519: Bool, name: String, pin: Bool, comment: String) async throws -> KeyInfo {
        try await using(pin: pin) { try await makeUsbKey(ed25519: ed25519, application: "ssh:" + name, pin: $0, alwaysPin: pin, comment: comment) }
    }
}
