import Foundation
import XCTest

@testable import AppLogic

/// The core has one too: a process of a server.
typealias Process = Foundation.Process

@MainActor
final class FakeServices: PlatformServices {
    var secrets: [String: Data] = [:]
    final class Shared { var secrets: [String: Data] = [:] }
    let icloud: Shared
    var clipboard: String?
    var opened: [URL] = []
    var notes: [(title: String, body: String)] = []
    var identity = true
    let deviceName: String
    init(_ name: String, _ shared: Shared = .init()) { (deviceName, icloud) = (name, shared) }
    func readSecret(_ name: String, shared: Bool) -> Data? { shared ? icloud.secrets[name] : secrets[name] }
    func writeSecret(_ name: String, _ value: Data?, shared: Bool) { if shared { icloud.secrets[name] = value } else { secrets[name] = value } }
    func open(_ url: URL) { opened.append(url) }
    func notify(title: String, body: String, sessionId: UUID?) { notes.append((title, body)) }
    func confirmIdentity(reason: String) async -> Bool { identity }
}
struct NoKeys: DeviceKeys {
    func signWithEnclave(tag: String, reason: String, data: Data) async throws -> Data { throw PlatformError.Cancelled }
    func signWithSecurityKey(_ request: SecurityKeyRequest) async throws -> SecurityKeySignature { throw PlatformError.Cancelled }
}
@MainActor
final class Screen: TerminalSurface {
    final class Box: @unchecked Sendable {
        let lock = NSLock()
        var data = Data()
        var text: String { lock.withLock { String(decoding: data, as: UTF8.self) } }
    }
    let box = Box()
    var size = PtySize(cols: 80, rows: 24, pixelWidth: 0, pixelHeight: 0)
    var applicationCursor = false
    var bracketedPaste = false
    var visibleText: String { box.text }
    var focused = 0
    func focus() { focused += 1 }
    init(_ s: Session) {
        let box = box
        s.surface = self
        s.output.attach { d in box.lock.withLock { box.data += d } }
    }
}

@MainActor
class AppCase: XCTestCase {
    var folder: URL!
    var processes: [Process] = []
    var apps: [AppModel] = []
    var screens: [Screen] = []

    override func setUp() async throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }
    override func tearDown() async throws {
        for a in apps {
            a.windows.forEach { a.close($0, endingSessions: true) }
            a.sync.pause()
        }
        for p in processes { try await stop(p) }
        try FileManager.default.removeItem(at: folder)
    }
    func app(_ name: String = "mac", services: FakeServices? = nil, cloud: CloudSync? = nil, server: URL? = nil) throws -> AppModel {
        let home = folder.appendingPathComponent(name + "-files")
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        let a = try AppModel(
            .init(
                databasePath: folder.appendingPathComponent(name + ".db").path, databaseKey: Data(repeating: 7, count: 32), services: services ?? FakeServices(name),
                keys: NoKeys(), cloud: cloud, server: server, hasLocalTerminal: true, localStart: home))
        apps.append(a)
        return a
    }
    func screen(_ s: Session) -> Screen {
        let x = Screen(s)
        screens.append(x)
        return x
    }
    func wait(_ what: String, _ seconds: Double = 15, _ done: @escaping () -> Bool, line: UInt = #line) async throws {
        let end = Date(timeIntervalSinceNow: seconds)
        while !done() {
            guard Date() < end else {
                XCTFail("waiting for \(what)", line: line)
                throw CancellationError()
            }
            try await Task.sleep(for: .milliseconds(10))
        }
    }
    @discardableResult
    func run(_ program: String, _ arguments: [String], environment: [String: String]? = nil, wait: Bool = true) throws -> Process {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: program)
        p.arguments = arguments
        if let environment { p.environment = environment }
        try p.run()
        if wait { p.waitUntilExit(); XCTAssertEqual(p.terminationStatus, 0) } else { processes.append(p) }
        return p
    }
    /// `waitUntilExit` never returns on Linux if the process left children behind.
    func stop(_ p: Process) async throws {
        guard p.isRunning else { return }
        kill(p.processIdentifier, SIGTERM)
        for _ in 0..<300 where p.isRunning { try await Task.sleep(for: .milliseconds(10)) }
    }
    func freePort() -> UInt16 { UInt16.random(in: 20000...32000) }
    func waitForPort(_ port: UInt16, seconds: Int = 4) async throws {
        for _ in 0..<seconds * 50 {
            let s = socket(AF_INET, streamSocket, 0)
            defer { close(s) }
            var a = sockaddr_in()
            a.sin_family = sa_family_t(AF_INET)
            a.sin_port = port.bigEndian
            a.sin_addr.s_addr = inet_addr("127.0.0.1")
            let ok = withUnsafePointer(to: &a) { $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(s, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) } }
            if ok == 0 { return }
            try await Task.sleep(for: .milliseconds(20))
        }
        XCTFail("nothing listens on \(port)")
    }
    private var streamSocket: Int32 {
        #if canImport(Glibc)
        Int32(SOCK_STREAM.rawValue)
        #else
        SOCK_STREAM
        #endif
    }
    /// An SSH server with one accepted key; returns a saved host in `app` that uses it.
    func sshHost(_ app: AppModel, _ label: String = "box") async throws -> String {
        let p = { (n: String) in self.folder.appendingPathComponent(n).path }
        let port = freePort()
        try run("/usr/bin/ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-f", p("host")])
        try run("/usr/bin/ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-f", p("id")])
        try? FileManager.default.createDirectory(atPath: "/run/sshd", withIntermediateDirectories: true)
        try """
        ListenAddress 127.0.0.1
        Port \(port)
        HostKey \(p("host"))
        AuthorizedKeysFile \(p("id.pub"))
        StrictModes no
        PidFile none
        PasswordAuthentication no
        UsePAM no
        Subsystem sftp internal-sftp
        LogLevel ERROR
        """.write(toFile: p("config"), atomically: true, encoding: .utf8)
        try run("/usr/sbin/sshd", ["-D", "-e", "-f", p("config")], wait: false)
        try await waitForPort(port)
        let info = try inspectKey(text: String(contentsOfFile: p("id"), encoding: .utf8), passphrase: nil)
        var k = blankKey()
        (k.label, k.algorithm, k.publicKey, k.privateKey) = ("test", info.algorithm, info.publicKey, info.privateKey)
        let key = try app.core.saveKey(vaultId: personal, id: nil, value: k)
        var h = blankHost()
        (h.label, h.address) = (label, "127.0.0.1")
        (h.settings.port, h.settings.username, h.settings.keyId) = (port, NSUserName(), key)
        let id = try app.core.saveHost(vaultId: personal, id: nil, value: h)
        app.library.refresh([.host, .key])
        return id
    }
}
