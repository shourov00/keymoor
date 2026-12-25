import AppLogic
import LocalAuthentication
import SwiftUI
import UserNotifications

#if os(macOS)
import AppKit
#else
import UIKit
#endif

@MainActor
final class Services: NSObject, PlatformServices, UNUserNotificationCenterDelegate {
    var onOpenSession: ((UUID) -> Void)?
    private var asked = false

    override init() {
        super.init()
        UNUserNotificationCenter.current().delegate = self
    }
    func readSecret(_ name: String, shared: Bool) -> Data? { (try? Keychain.read(name, shared: shared)) ?? nil }
    func writeSecret(_ name: String, _ value: Data?, shared: Bool) { try? Keychain.write(name, value, shared: shared) }

    var clipboard: String? {
        get { Clipboard.text }
        set { Clipboard.text = newValue }
    }
    #if os(macOS)
    func open(_ url: URL) { NSWorkspace.shared.open(url) }
    let deviceName = Host.current().localizedName ?? "Mac"
    #else
    func open(_ url: URL) { UIApplication.shared.open(url) }
    let deviceName = UIDevice.current.name
    #endif

    func notify(title: String, body: String, sessionId: UUID?) {
        Task {
            let center = UNUserNotificationCenter.current()
            if !asked {
                asked = true
                _ = try? await center.requestAuthorization(options: [.alert, .sound, .badge])
            }
            let c = UNMutableNotificationContent()
            (c.title, c.body, c.sound) = (title, String(body.prefix(300)), .default)
            if let sessionId {
                c.userInfo = ["session": sessionId.uuidString]
                c.threadIdentifier = sessionId.uuidString
            }
            try? await center.add(UNNotificationRequest(identifier: UUID().uuidString, content: c, trigger: nil))
        }
    }
    func confirmIdentity(reason: String) async -> Bool {
        (try? await LAContext().evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)) ?? false
    }
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent n: UNNotification) async -> UNNotificationPresentationOptions { [.banner, .sound] }
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive r: UNNotificationResponse) async {
        guard let text = r.notification.request.content.userInfo["session"] as? String, let id = UUID(uuidString: text) else { return }
        await MainActor.run { self.onOpenSession?(id) }
    }
}
