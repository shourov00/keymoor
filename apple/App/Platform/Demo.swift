import AppLogic
import Foundation

/// `-demo` starts with made-up data, a database of its own and nothing from the Keychain or iCloud. The
/// user interface tests and the pictures use it. Only in debug builds.
@MainActor
final class DemoServices: PlatformServices {
    private var secrets: [String: Data] = [:]
    func readSecret(_ name: String, shared: Bool) -> Data? { secrets[name] }
    func writeSecret(_ name: String, _ value: Data?, shared: Bool) { secrets[name] = value }
    var clipboard: String?
    func open(_ url: URL) {}
    func notify(title: String, body: String, sessionId: UUID?) {}
    func confirmIdentity(reason: String) async -> Bool { true }
    let deviceName = "Demo"
}

@MainActor
enum Demo {
    static let sessions: [FirebaseSession] = {
        let now = Int64(Date().timeIntervalSince1970)
        func s(_ id: String, _ label: String, _ system: String, days: Int64, seen: Int64, ended: Int64? = nil, by: String? = nil, erased: Bool = false, here: Bool = false) -> FirebaseSession {
            FirebaseSession(id: id, about: DeviceInfo(label: label, system: system, app: system.isEmpty ? "" : "1.0"), began: now - days * 86_400, seen: now - seen, ended: ended.map { now - $0 }, endedBy: by, erase: erased, erased: erased, isThisDevice: here, opensVault: ended == nil)
        }
        return [
            s("1", "MacBook Pro", "macOS 26.2", days: 40, seen: 60, here: true), s("2", "iPad", "iPadOS 26.2", days: 12, seen: 300), s("3", "Chrome on Mac", "", days: 5, seen: 9_000),
            s("4", "Old iPhone", "iOS 26.0", days: 200, seen: 95 * 86_400), s("5", "Lost iPad", "iPadOS 26.1", days: 90, seen: 30 * 86_400, ended: 29 * 86_400, by: "MacBook Pro", erased: true),
        ]
    }()
    static func fill(_ app: AppModel) throws {
        let core = app.core
        // A blinking cursor makes the tests wait for a stillness that never comes.
        app.preferences.cursorBlinks = false
        func group(_ name: String, _ color: String, user: String) throws -> String {
            var g = blankGroup()
            (g.label, g.settings.colorTag, g.settings.username) = (name, color, user)
            return try core.saveGroup(vaultId: personal, id: nil, value: g)
        }
        let production = try group("Production", "#E5484D", user: "deploy")
        let home = try group("Home Lab", "#3FB950", user: "pi")
        for (name, address, g, tags, icon, star) in [
            ("web-1", "web-1.example.com", production, ["web", "eu"], "ubuntu", true), ("web-2", "web-2.example.com", production, ["web", "us"], "ubuntu", false),
            ("database", "db.example.com", production, ["postgres", "eu"], "debian", true), ("nas", "192.0.2.20", home, ["storage"], "alpine", false),
            ("raspberry", "192.0.2.21", home, ["home"], "raspbian", false), ("build", "build.example.com", nil, ["ci"], "fedora", true), ("mac-mini", "192.0.2.30", nil, ["ci"], "macos", false),
        ] as [(String, String, String?, [String], String, Bool)] {
            var h = blankHost()
            (h.label, h.address, h.groupId, h.tags, h.icon, h.favorite) = (name, address, g, tags, icon, star)
            // Something for the security check to find.
            if g == home { h.settings.password = "made up for the demo" }
            _ = try core.saveHost(vaultId: personal, id: nil, value: h)
        }
        let env = ProcessInfo.processInfo.environment
        if let port = env["DEMO_PORT"].flatMap(UInt16.init), let user = env["DEMO_USER"], let key = env["DEMO_KEY"].flatMap({ Data(base64Encoded: $0) }) {
            let i = try inspectKey(text: String(decoding: key, as: UTF8.self), passphrase: nil)
            var k = blankKey()
            (k.label, k.algorithm, k.publicKey, k.privateKey) = ("Test key", i.algorithm, i.publicKey, i.privateKey)
            var h = blankHost()
            (h.label, h.address, h.settings.port, h.settings.username) = ("live", "127.0.0.1", port, user)
            h.settings.keyId = try core.saveKey(vaultId: personal, id: nil, value: k)
            h.icon = "macos"
            let id = try core.saveHost(vaultId: personal, id: nil, value: h)
            var r = blankPortRule()
            (r.label, r.kind, r.hostId, r.bindAddress, r.bindPort) = ("Browse through live", .dynamic, id, "127.0.0.1", 18080)
            _ = try core.savePortRule(vaultId: personal, id: nil, value: r)
        }
        for (name, script) in [("Disk space", "df -h"), ("Greeting", "echo hello {{name:world}}"), ("Restart web server", "sudo systemctl restart nginx")] {
            var s = blankSnippet()
            (s.label, s.script) = (name, script)
            _ = try core.saveSnippet(vaultId: personal, id: nil, value: s)
        }
        let made = try generateKey(kind: .ed25519, comment: "demo", passphrase: nil)
        var k = blankKey()
        (k.label, k.algorithm, k.publicKey, k.privateKey) = ("Laptop", made.algorithm, made.publicKey, made.privateKey)
        _ = try core.saveKey(vaultId: personal, id: nil, value: k)
        let hosts = try core.hosts(vaultId: nil), now = Int64(Date().timeIntervalSince1970)
        for (name, ago, minutes, device, saved, comment) in [
            ("web-1", 25, 12, "MacBook Pro", false, ""), ("database", 190, 48, "MacBook Pro", true, "Moved to the new disk"), ("raspberry", 1500, 6, "iPad Pro", false, ""), ("build", 9000, 95, "MacBook Pro", true, ""), ("nas", 43_000, 3, "iPhone", false, ""),
        ] as [(String, Int64, Int64, String, Bool, String)] {
            guard let h = hosts.first(where: { $0.value.label == name }) else { continue }
            let from = now - ago * 60
            _ = try core.saveSessionLog(vaultId: personal, id: nil, value: .init(
                hostId: h.id, title: name, startedAt: from, endedAt: from + minutes * 60, device: "demo", deviceName: device, protocol: .ssh, username: h.value.groupId == nil ? "root" : "deploy",
                byteCount: 0, firstChunk: 0, chunkCount: 0, bookmarked: saved, comment: comment, columns: 120, rows: 36))
        }
        app.library.refresh([.host, .group, .snippet, .key, .portRule, .sessionLog])
        #if DEBUG
        if env["DEMO_MACHINES"] != nil, let server = hosts.first(where: { $0.value.label == "web-1" })?.id {
            let t = Double(now), id = { (name: String) in hosts.first { $0.value.label == name }?.id ?? "" }
            let all = [("mac-mini", "macOS 27.2", UInt16(20_001), true), ("nas", "Alpine Linux 3.23", 20_002, true), ("raspberry", "Debian GNU/Linux 13", 20_003, false)]
            app.machines.pretend(.init(problem: nil, ready: true, outdated: false, machines: all.map {
                .init(id: $0.0, name: $0.0, system: $0.1, user: "ann", port: $0.2, added: t - 900_000, online: $0.3, since: $0.3 ? t - 7500 : nil, seen: $0.3 ? t : t - 90_000)
            }, asking: [.init(id: "a", code: "kX3v 9QpL", offer: .init(name: "study-pc", system: "Windows 11 Pro", user: "ann", sshd: 22, key: "", hostKeys: []))]), through: server, hosts: all.map { .init(serverId: server, port: $0.2, hostId: id($0.0)) })
        }
        #endif
    }
}
