import Foundation
import Observation

@MainActor @Observable
public final class AppLock {
    public private(set) var isLocked = false
    public private(set) var isCovered = false
    public private(set) var wrongTries = 0
    public private(set) var waitUntil: Date?
    @ObservationIgnored unowned let app: AppModel
    @ObservationIgnored private var leftAt: Date?
    init(app: AppModel) {
        self.app = app
        // Restarting the app does not give new tries.
        let kept = ((try? app.core.localPreference(name: "lock-tries")) ?? "").split(separator: " ").compactMap { Double($0) }
        if kept.count == 2 { (wrongTries, waitUntil) = (Int(kept[0]), kept[1] > 0 ? Date(timeIntervalSince1970: kept[1]) : nil) }
    }
    private func keepTries() { try? app.core.setLocalPreference(name: "lock-tries", value: "\(wrongTries) \(waitUntil?.timeIntervalSince1970 ?? 0)") }

    public struct Settings: Codable, Equatable, Sendable {
        public var enabled = false
        public var biometrics = true
        /// Seconds outside the app before it locks.
        public var delay = 60.0
        public init() {}
    }
    /// Only for this device, so they are not synced.
    public var settings: Settings {
        get {
            access(keyPath: \.settings)
            return (try? app.core.localPreference(name: "lock")).flatMap { try? JSONDecoder().decode(Settings.self, from: Data($0.utf8)) } ?? .init()
        }
        set {
            withMutation(keyPath: \.settings) { app.attempt { try app.core.setLocalPreference(name: "lock", value: String(decoding: JSONEncoder().encode(newValue), as: UTF8.self)) } }
        }
    }
    public var hasPin: Bool { app.services.readSecret("pin", shared: false) != nil }
    public func setPin(_ pin: String?) {
        guard let pin else { return app.services.writeSecret("pin", nil, shared: false) }
        app.attempt { app.services.writeSecret("pin", try hashPin(pin: pin), shared: false) }
    }
    public func lock() {
        guard settings.enabled || hasPin else { return app.report("Set up the app lock in Settings first.") }
        isLocked = true
    }
    func started() { if settings.enabled { isLocked = true } }
    func left() {
        guard settings.enabled else { return }
        isCovered = true
        if leftAt == nil { leftAt = Date() }
    }
    func returned() {
        isCovered = false
        if let l = leftAt, settings.enabled, Date().timeIntervalSince(l) >= settings.delay { isLocked = true }
        leftAt = nil
    }
    public func unlock(pin: String) -> Bool {
        if let w = waitUntil, w > Date() { return false }
        guard let stored = app.services.readSecret("pin", shared: false) else { return false }
        let ok = checkPin(pin: pin, stored: stored)
        if ok { (isLocked, wrongTries, waitUntil) = (false, 0, nil) } else {
            wrongTries += 1
            if wrongTries >= 5 { waitUntil = Date().addingTimeInterval(min(30 * pow(2, Double(wrongTries - 5)), 3600)) }
        }
        keepTries()
        return ok
    }
    public func unlockWithBiometrics() async {
        // Without a PIN the system's own check is the only way in.
        guard isLocked, settings.biometrics || !hasPin else { return }
        if await app.services.confirmIdentity(reason: "Unlock your servers") {
            (isLocked, wrongTries, waitUntil) = (false, 0, nil)
            keepTries()
        }
    }
}
