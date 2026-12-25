import Foundation
import XCTest

@testable import CoreKit

final class App: Platform, @unchecked Sendable {
    let lock = NSLock()
    var kinds: [ItemKind] = []
    func dataChanged(kinds: [ItemKind]) { lock.withLock { self.kinds += kinds } }
    func signWithEnclave(tag: String, reason: String, data: Data) async throws -> Data { throw PlatformError.Cancelled }
    func signWithSecurityKey(request: SecurityKeyRequest) async throws -> SecurityKeySignature { throw PlatformError.Cancelled }
}
/// Takes a moment for each answer, as people do.
final class User: ConnectionPrompts, @unchecked Sendable {
    let lock = NSLock()
    var asked: [String] = []
    func note(_ s: String) async {
        try? await Task.sleep(for: .milliseconds(30))
        lock.withLock { asked.append(s) }
    }
    func verifyHostKey(info: HostKeyInfo) async -> Bool { await note("key " + info.algorithm); return true }
    func username(host: String) async -> String? { await note("user"); return NSUserName() }
    func password(user: String, host: String, failed: Bool) async -> Secret? { nil }
    func keyPassphrase(key: String, failed: Bool) async -> Secret? { nil }
    func keyboardInteractive(name: String, instructions: String, prompts: [KeyboardPrompt]) async -> [String]? { nil }
    func banner(text: String) {}
    func step(kind: StepKind, text: String) { lock.withLock { asked.append(text) } }
}
final class Screen: TerminalEvents, @unchecked Sendable {
    let condition = NSCondition()
    var bytes = 0
    var tail = Data()
    var states: [SessionState] = []
    func output(data: Data) {
        condition.withLock {
            bytes += data.count
            tail = (tail + data.suffix(4096)).suffix(8192)
            condition.broadcast()
        }
    }
    func state(state: SessionState) { condition.withLock { states.append(state); condition.broadcast() } }
    func shell(event: ShellEvent) {}
    func passwordPrompt(asking: Bool) {}
    func wait(_ what: String, _ seconds: Double = 15, _ done: () -> Bool) {
        condition.withLock {
            let end = Date(timeIntervalSinceNow: seconds)
            while !done() {
                guard condition.wait(until: end) else { return XCTFail("waiting for \(what): \(String(decoding: tail, as: UTF8.self)) \(states)") }
            }
        }
    }
    func wait(text: String) { wait(text) { String(decoding: tail, as: UTF8.self).contains(text) } }
}

final class Ended: @unchecked Sendable {
    private let lock = NSLock()
    private var done = false
    var value: Bool { lock.withLock { done } }
    func set() { lock.withLock { done = true } }
}
func silentServer() throws -> (Int32, UInt16) {
    #if canImport(Glibc)
    let s = socket(AF_INET, Int32(SOCK_STREAM.rawValue), 0)
    #else
    let s = socket(AF_INET, SOCK_STREAM, 0)
    #endif
    var a = sockaddr_in()
    a.sin_family = sa_family_t(AF_INET)
    a.sin_addr.s_addr = inet_addr("127.0.0.1")
    var size = socklen_t(MemoryLayout<sockaddr_in>.size)
    let ok = withUnsafeMutablePointer(to: &a) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(s, $0, size) == 0 && listen(s, 8) == 0 && getsockname(s, $0, &size) == 0 }
    }
    guard ok else { throw POSIXError(.EADDRINUSE) }
    return (s, UInt16(bigEndian: a.sin_port))
}

final class CoreTests: XCTestCase {
    var folder: URL!
    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }
    override func tearDownWithError() throws { try FileManager.default.removeItem(at: folder) }
    func open(_ app: App = App()) throws -> Core {
        try Core.open(path: folder.appendingPathComponent("db").path, key: Data(repeating: 1, count: 32), platform: app)
    }

    func testItemsSurviveReopening() throws {
        let app = App()
        var id = ""
        do {
            let core = try open(app)
            var h = blankHost()
            h.label = "wéb 🚀"
            h.settings.port = 2222
            h.settings.env = [EnvVar(name: "A", value: "b")]
            id = try core.saveHost(vaultId: "personal", id: nil, value: h)
            XCTAssertEqual(app.kinds, [.host])
            XCTAssertThrowsError(try core.saveHost(vaultId: "missing", id: nil, value: h)) { XCTAssertNotNil($0.userText) }
        }
        let h = try XCTUnwrap(try open().host(id: id)).value
        XCTAssertEqual(h.title, "wéb 🚀")
        XCTAssertEqual(h.settings.port, 2222)
        XCTAssertEqual(h.settings.env, [EnvVar(name: "A", value: "b")])
        XCTAssertThrowsError(try Core.open(path: folder.appendingPathComponent("db").path, key: Data(repeating: 2, count: 32), platform: app))
        XCTAssertGreaterThan(builtinThemes().count, 20)
    }

    func testCancelledTaskEndsTheConnectionAttempt() async throws {
        let core = try open()
        // Accepts connections but never says a word.
        let (listener, port) = try silentServer()
        defer { close(listener) }
        var h = blankHost()
        h.address = "127.0.0.1"
        h.settings.port = port
        h.settings.connectTimeoutSecs = 60
        let id = try core.saveHost(vaultId: "personal", id: nil, value: h)
        let user = User()
        let task = Task { try await core.runCommand(hostId: id, command: "true", prompts: user) }
        let ended = Ended()
        Task { _ = await task.result; ended.set() }
        try await Task.sleep(for: .milliseconds(500))
        XCTAssertFalse(ended.value, "it should still be waiting for the server")
        let start = Date()
        task.cancel()
        guard case .failure(let e) = await task.result else { return XCTFail() }
        XCTAssertLessThan(Date().timeIntervalSince(start), 2)
        XCTAssertNil(e.userText, "cancelling is not an error to show")
    }

    #if os(macOS) || os(Linux)
    func testLocalTerminalAndThroughput() async throws {
        let core = try open()
        let screen = Screen()
        let size = PtySize(cols: 100, rows: 30, pixelWidth: 0, pixelHeight: 0)
        let t = core.openLocalTerminal(options: LocalShellOptions(size: size, program: nil, directory: folder.path), events: screen)
        screen.wait("the shell") { screen.states.contains(.connected) }
        t.write(data: Data("echo from-swift-$((6*7))\r".utf8))
        screen.wait(text: "from-swift-42")
        let megabytes = 200
        let before = screen.bytes
        let start = Date()
        t.write(data: Data("head -c \(megabytes)000000 /dev/zero | tr '\\0' x; echo; echo all-$((1+1))\r".utf8))
        screen.wait("the flood", 60) { screen.bytes - before >= megabytes * 1_000_000 }
        let speed = Double(megabytes) / Date().timeIntervalSince(start)
        print("throughput: \(Int(speed)) MB/s")
        XCTAssertGreaterThan(speed, 5)
        screen.wait(text: "all-2")
        t.close()
        screen.wait("the end") { screen.states.last == .closed }
    }
    #endif
}
