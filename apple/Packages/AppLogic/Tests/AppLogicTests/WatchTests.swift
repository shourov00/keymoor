#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import CoreKit
import Foundation
import XCTest

@testable import AppLogic

private let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../../..").standardizedFileURL

private func silentServer(_ port: UInt16) -> Int32 {
    #if canImport(Glibc)
    let s = socket(AF_INET, Int32(SOCK_STREAM.rawValue), 0)
    #else
    let s = socket(AF_INET, SOCK_STREAM, 0)
    #endif
    var a = sockaddr_in()
    a.sin_family = sa_family_t(AF_INET)
    a.sin_port = port.bigEndian
    a.sin_addr.s_addr = inet_addr("127.0.0.1")
    let bound = withUnsafePointer(to: &a) { $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(s, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) } }
    XCTAssertEqual([bound, listen(s, 8)], [0, 0])
    return s
}

@MainActor
final class WatchTests: AppCase {
    func testLooksAtAServer() async throws {
        let app = try app(), id = try await sshHost(app), w = app.server(id)
        XCTAssertTrue(app.server(id) === w)
        w.look()
        try await wait("the unknown key") { !app.prompts.open.isEmpty }
        app.prompts.answer(app.prompts.open[0], .yes)
        try await wait("numbers", 30) { w.samples.count >= 2 && w.facts != nil }
        XCTAssertEqual(w.state, .live)
        XCTAssertGreaterThan(w.samples[0].sample.memory.total, 0)

        let log = folder.appendingPathComponent("a.log")
        try "one\ntwo error: no\n".write(to: log, atomically: true, encoding: .utf8)
        let r = LogReader(w, .file(path: log.path))
        r.start()
        try await wait("lines") { r.lines.count == 2 }
        let f = try FileHandle(forWritingTo: log)
        try f.seekToEnd()
        r.isPaused = true
        try f.write(contentsOf: Data("three\n".utf8))
        try await Task.sleep(for: .milliseconds(1500))
        XCTAssertEqual(r.lines.count, 2)
        r.isPaused = false
        try await wait("the held line") { r.lines.last?.line.text.contains("three") == true }
        XCTAssertEqual(LogReader.filter(r.lines, level: nil, text: "TWO").count, 1)
        XCTAssertEqual(LogReader.filter(r.lines, level: .error, text: "").count, 1)
        try await r.find("one")
        XCTAssertEqual(r.search?.lines.count, 1)
        r.backToLive()
        XCTAssertNil(r.search)
        r.stop()

        w.rest()
        w.close()
        XCTAssertEqual(w.state, .ended(""))
        XCTAssertFalse(w.samples.isEmpty)
    }
    func testSaysWhyAServerCannotBeSeen() async throws {
        let app = try app()
        var h = blankHost()
        (h.label, h.address, h.settings.port, h.settings.username) = ("gone", "127.0.0.1", 1, "x")
        let w = app.server(try app.core.saveHost(vaultId: personal, id: nil, value: h))
        w.look()
        try await wait("the end") { if case .ended(let t) = w.state { !t.isEmpty } else { false } }
        w.rest()
    }

    /// Started by scripts/test-hub.sh.
    func testPutsTheHubOnAServer() async throws {
        let e = ProcessInfo.processInfo.environment
        guard let port = e["HUB_TEST_PORT"].flatMap(UInt16.init), let file = e["HUB_TEST_KEY"], let program = e["HUB_TEST_PROGRAM"] else { throw XCTSkip("no server: scripts/test-hub.sh") }
        let services = FakeServices("mac"), app = try app(services: services), m = app.monitors!
        let info = try inspectKey(text: String(contentsOfFile: file, encoding: .utf8), passphrase: nil)
        var key = blankKey()
        (key.label, key.algorithm, key.publicKey, key.privateKey) = ("test", info.algorithm, info.publicKey, info.privateKey)
        let k = try app.core.saveKey(vaultId: personal, id: nil, value: key)
        var h = blankHost()
        (h.label, h.address, h.settings.port, h.settings.username, h.settings.keyId) = ("box", "127.0.0.1", port, "root", k)
        let id = try app.core.saveHost(vaultId: personal, id: nil, value: h)
        let user = Task { while !Task.isCancelled { if let q = app.prompts.open.first { app.prompts.answer(q, .yes) }; try? await Task.sleep(for: .milliseconds(50)) } }
        defer { user.cancel() }

        let before = try await m.hub(on: id)
        XCTAssertNil(before.build)
        do { try await m.install(on: id) { _ in }; XCTFail("there is no program") } catch { XCTAssertTrue(error is HubProblem, "\(error)") }
        app.hubProgram = { _ in try? Data(contentsOf: URL(fileURLWithPath: program)) }
        var steps: [Monitors.InstallStep] = []
        try await m.install(on: id) { steps.append($0) }
        XCTAssertTrue(steps.first == .connecting && steps.contains(.starting) && steps.contains(.signingIn), "\(steps)")
        XCTAssertEqual([m.server, m.address(from: id)], [id, m.hub?.absoluteString])
        XCTAssertNil(m.address(from: "another"))
        XCTAssertNil(m.statusAddress)
        XCTAssertNil(m.problem)
        XCTAssertEqual(m.list, [])
        let same = await m.hasUpdate()
        XCTAssertFalse(same)

        var c = MonitorConfig(.port)
        (c.name, c.host, c.port) = ("SSH", "127.0.0.1", 22)
        let one = try await m.save(c)
        try await wait("the first check", 30) { Task { try? await m.refresh() }; return m.list?.first?.state == .up }
        let box = try await m.watch(host: id, address: XCTUnwrap(m.address(from: id)), security: false)
        try await wait("numbers", 30) { Task { try? await m.refresh() }; return m.list?.first { $0.id == box }?.facts != nil }
        try await m.forget(host: id)

        // After a restart of the app, and in the background, where nobody is asked.
        m.pause()
        let again = Monitors(app: app)
        XCTAssertEqual(again.server, id)
        try await again.refresh()
        XCTAssertEqual(again.list?.contains { $0.id == one }, true)

        await again.disconnect()
        XCTAssertNil(again.hub)
        try await again.join(id) { _ in }
        XCTAssertEqual(again.list?.contains { $0.id == one }, true)
        app.hubProgram = { _ in Data("newer".utf8) }
        let newer = await again.hasUpdate()
        XCTAssertTrue(newer)
        try await again.uninstall()
        XCTAssertNil(again.server)
        let after = try await m.hub(on: id)
        XCTAssertNil(after.build)
    }

    private func hub(_ port: UInt16, data: String = "hub") async throws -> String {
        let p = Process(), out = folder.appendingPathComponent("hub-\(UUID().uuidString).txt")
        p.executableURL = root.appendingPathComponent("core/target/debug/hub")
        try XCTSkipUnless(FileManager.default.isExecutableFile(atPath: p.executableURL!.path), "no hub: cargo build -p hub")
        _ = FileManager.default.createFile(atPath: out.path, contents: nil)
        p.environment = ["HUB_LISTEN": "127.0.0.1:\(port)", "HUB_DATA": folder.appendingPathComponent(data).path, "HUB_WEB": folder.path, "PATH": "/usr/bin:/bin"]
        p.standardOutput = try FileHandle(forWritingTo: out)
        try p.run()
        processes.append(p)
        try await waitForPort(port)
        // The port opens just before the link is printed.
        var link: String?
        for _ in 0..<50 {
            link = try String(contentsOf: out, encoding: .utf8).split(separator: "\n").first { $0.contains("#key=") }.map { $0.trimmingCharacters(in: .whitespaces) }
            if link != nil { break }
            try await Task.sleep(for: .milliseconds(100))
        }
        return try XCTUnwrap(link)
    }
    func testHubAddresses() throws {
        XCTAssertEqual(try Monitors.parse(" https://hub.example.com/#key=abc \n").hub.absoluteString, "https://hub.example.com")
        XCTAssertEqual(try Monitors.parse("http://192.168.1.5:8484/#key=abc").key, "abc")
        XCTAssertThrowsError(try Monitors.parse("http://hub.example.com/#key=abc")) { XCTAssertEqual($0 as? HubProblem, .insecure) }
        for bad in ["https://hub.example.com", "hub.example.com/#key=a", "ftp://localhost/#key=a", "https://hub.example.com/#key="] {
            XCTAssertThrowsError(try Monitors.parse(bad)) { XCTAssertEqual($0 as? HubProblem, .address, bad) }
        }
        for near in ["localhost", "10.0.0.1", "172.20.1.1", "mac.local", "[fd00::1]"] { XCTAssertTrue(Monitors.isNear(near), near) }
        for far in ["172.32.0.1", "8.8.8.8", "10.example.com", "fd.example.com", "10.0.0.1.example.com"] { XCTAssertFalse(Monitors.isNear(far), far) }
    }
    func testWatchesThroughTheHub() async throws {
        let services = FakeServices("mac"), app = try app(services: services), m = app.monitors!
        let port = freePort(), link = try await hub(port)
        XCTAssertNil(m.hub)
        do { try await m.connect(link + "x"); XCTFail("a wrong key") } catch { XCTAssertEqual(error as? HubProblem, .wrongKey) }
        try await m.connect(link)
        XCTAssertEqual(m.list, [])
        XCTAssertEqual(services.secrets["hub-session"].map { String(decoding: $0, as: UTF8.self).hasPrefix("hub=") }, true)

        var c = MonitorConfig(.port)
        (c.host, c.port, c.every, c.tries) = ("127.0.0.1", Int(port), 5, 1)
        XCTAssertTrue(c.isComplete)
        let id = try await m.save(c.tidied)
        func now(_ s: Monitor.State) async throws {
            for _ in 0..<100 {
                try await m.refresh()
                if m.list?.first(where: { $0.id == id })?.state == s { return }
                try await Task.sleep(for: .milliseconds(100))
            }
            XCTFail("never \(s)")
        }
        try await now(.up)
        XCTAssertEqual(m.list?[0].config.name, "127.0.0.1")
        XCTAssertNotNil(m.list?[0].lastAnswer)
        c.port = 1
        try await m.save(c.tidied, id: id)
        try await now(.down)
        XCTAssertEqual(m.down, 1)
        XCTAssertEqual(services.notes.map(\.title), ["127.0.0.1 is down"])
        c.port = Int(port)
        try await m.save(c.tidied, id: id)
        try await now(.up)
        XCTAssertEqual(services.notes.last?.title, "127.0.0.1 is back")
        try await m.check(id)
        let h = try await m.history(id, hours: 24)
        XCTAssertEqual(h.incidents.count, 1)
        XCTAssertFalse(h.points.isEmpty || h.days.isEmpty)
        XCTAssertNotNil(h.uptime.day)
        do { c.name = ""; try await m.save(c); XCTFail("no name") } catch { XCTAssertEqual(error as? HubProblem, .failed("a name is missing")) }

        for k in MonitorKind.allCases {
            var c = MonitorConfig(k)
            c.name = k.title
            if k == .web { (c.url, c.headers, c.certificateDays) = ("http://127.0.0.1:\(port)/", [["A", "b"]], 7) }
            if k == .port || k == .ping || k == .dns { (c.host, c.port) = ("127.0.0.1", k == .port ? 80 : nil) }
            if k == .server { c.host = "some-host" }
            (c.paused, c.every, c.remind) = (true, 60, 6)
            let id = try await m.save(c)
            try await m.refresh()
            let back = try XCTUnwrap(m.list?.first { $0.id == id })
            XCTAssertEqual(back.config, c)
            XCTAssertEqual(back.token != nil, k.calls)
            XCTAssertEqual(back.state, .paused)
        }
        XCTAssertNotNil(m.monitor(host: "some-host"))

        var ch = Channel(.webhook)
        ch.url = "http://127.0.0.1:\(port)/api/health"
        ch.id = try await m.save(ch)
        XCTAssertEqual(m.channels?.map(\.name), ["Webhook"])
        do { try await m.test(ch.id); XCTFail("the hub does not take messages there") } catch { XCTAssertNotNil(error as? HubProblem) }
        var page = try await m.statusPage()
        XCTAssertFalse(page.on)
        page = .init(on: true, title: "Is it up?", text: "Ours", monitors: [id])
        try await m.save(page)
        let saved = try await m.statusPage()
        XCTAssertEqual(saved, page)
        let (html, _) = try await URLSession.shared.data(from: try XCTUnwrap(m.statusAddress))
        XCTAssertTrue(String(decoding: html, as: UTF8.self).contains("Is it up?"))

        try await m.remove(ch)
        XCTAssertEqual(m.channels, [])
        XCTAssertTrue(m.list!.contains { $0.id == id })
        try await m.remove(m.list!.first { $0.id == id }!)
        XCTAssertFalse(m.list!.contains { $0.id == id })

        let again = Monitors(app: app)
        try await again.refresh()
        XCTAssertEqual(again.list?.count, 6)
        await m.disconnect()
        XCTAssertNil(m.hub)
        XCTAssertNil(services.secrets["hub-session"])
        do { try await again.refresh(); XCTFail("signed out") } catch { XCTAssertEqual(again.problem, .signedOut) }
        XCTAssertNil(again.hub)
    }
    func testWatchesThroughSeveralHubs() async throws {
        let services = FakeServices("mac"), app = try app(services: services), hubs = app.hubs!
        let ports = [freePort(), freePort()]
        let first = hubs.current
        try await first.connect(try await hub(ports[0], data: "one"))

        hubs.add("a-host")
        XCTAssertFalse(hubs.current === first)
        XCTAssertEqual(hubs.current.installing, "a-host")
        hubs.current.installing = nil
        hubs.endAdding()
        XCTAssertTrue(hubs.current === first)
        XCTAssertEqual(hubs.all.count, 1)

        hubs.add("a-host")
        let second = hubs.current
        try await second.connect(try await hub(ports[1], data: "two"))
        second.installing = nil
        hubs.endAdding()
        XCTAssertTrue(hubs.current === second)

        var c = MonitorConfig(.port)
        (c.host, c.port, c.every, c.tries) = ("127.0.0.1", 1, 5, 1)
        try await first.save(c.tidied)
        try await second.save(c.tidied)
        c = MonitorConfig(.server)
        (c.name, c.host) = ("Box", "a-host")
        let box = try await second.save(c)
        for _ in 0..<100 where hubs.down < 2 {
            try await first.refresh()
            try await second.refresh()
            try await Task.sleep(for: .milliseconds(100))
        }
        XCTAssertEqual([first.down, second.down, hubs.down], [1, 1, 2])

        hubs.choose(first)
        hubs.watch("a-host")
        XCTAssertTrue(hubs.current === second)
        XCTAssertEqual(second.open, box)

        let again = try self.app(services: services).hubs!
        XCTAssertEqual(again.connected.map(\.hub), [first.hub, second.hub])

        await second.disconnect()
        XCTAssertTrue(hubs.current === first)
        XCTAssertEqual(hubs.all.count, 1)
        XCTAssertNotNil(services.secrets["hub-session"])
        XCTAssertEqual(try self.app(services: services).hubs.connected.map(\.hub), [first.hub])
    }
    func testLeavesAHubWhoseServerIsDown() async throws {
        let services = FakeServices("mac"), before = try app(services: services)
        // Connections are accepted, but nobody ever says anything.
        let port = freePort(), silent = silentServer(port)
        var h = blankHost()
        (h.label, h.address, h.settings.port, h.settings.username) = ("gone", "127.0.0.1", port, "x")
        let id = try before.core.saveHost(vaultId: personal, id: nil, value: h)
        try before.core.setLocalPreference(name: "hub", value: "http://127.0.0.1:8484")
        try before.core.setLocalPreference(name: "hub-server", value: id)
        services.secrets["hub-session"] = Data("hub=x".utf8)

        let app = try app(services: services), m = app.monitors!
        XCTAssertEqual([m.server, m.title], [id, "gone"])
        let asking = Task { try? await m.refresh() }
        try await Task.sleep(for: .milliseconds(200))
        let leaving = Task { await m.disconnect() }
        try await wait("the hub to be gone", 2) { m.hub == nil }
        XCTAssertNil(services.secrets["hub-session"])
        // Ends the waiting connections, so that the test does not have to sit out their timeout.
        close(silent)
        await asking.value
        XCTAssertNil(m.problem)
        await leaving.value
    }

    /// Google and its database, stood in for on this computer. Skips the test without the emulator.
    private func startGoogle(rules text: String) async throws {
        let store = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".cache/firebase/emulators")
        let jar = try? FileManager.default.contentsOfDirectory(at: store, includingPropertiesForKeys: nil).first { $0.pathExtension == "jar" }
        try XCTSkipIf(jar == nil, "no Firestore emulator")
        #if os(macOS)
        // The core that is delivered only talks to Google itself.
        try XCTSkipIf(ProcessInfo.processInfo.environment["DEBUG_CORE"] == nil, "needs a debug build of the core")
        #endif
        let (db, google) = (freePort(), freePort())
        let rules = folder.appendingPathComponent("rules")
        try text.write(to: rules, atomically: true, encoding: .utf8)
        try run("/usr/bin/env", ["java", "-jar", jar!.path, "--host", "127.0.0.1", "--port", "\(db)", "--rules", rules.path], wait: false)
        try run("/usr/bin/env", ["python3", "-I", URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("google.py").path, "\(google)"], wait: false)
        try await waitForPort(google)
        try await waitForPort(db, seconds: 30)
        setenv("FIREBASE_TEST_ENDPOINTS", "http://127.0.0.1:\(db) http://127.0.0.1:\(google)", 1)
    }
    private func rules(_ name: String) throws -> String { try String(contentsOf: root.appendingPathComponent("services/firebase/\(name)"), encoding: .utf8) }

    func testSharesTheBuiltInProject() async throws {
        try await startGoogle(rules: rules("everyone.rules"))
        defer { unsetenv("FIREBASE_TEST_ENDPOINTS") }
        func device(_ name: String, _ account: String) async throws -> AppModel {
            let a = try app(name, services: FakeServices(name, .init()))
            a.sync.sharedProject = "demo-moor"
            a.sync.start()
            XCTAssertFalse(a.sync.isShared)
            try a.sync.setFirebaseProject("projectId: \"demo-moor\", apiKey: \"key\"")
            XCTAssertTrue(a.sync.isShared)
            try await a.sync.signInToFirebase(account)
            var h = blankHost()
            (h.label, h.address) = (name, "x.example")
            _ = try a.core.saveHost(vaultId: personal, id: nil, value: h)
            XCTAssertEqual(a.library.vault(personal)?.syncLogs, true)
            try await a.sync.use(.firebase)
            try await wait("the first round of \(name)") { a.sync.phase == .upToDate }
            return a
        }
        let ann = try await device("ann's", "ann")
        let eve = try await device("eve's", "eve")
        // Each has a new vault, and logs stay out of the shared space.
        for a in [ann, eve] {
            XCTAssertNotNil(a.sync.newRecoveryKey)
            XCTAssertEqual(a.library.vault(personal)?.syncLogs, false)
        }
        try await ann.sync.deleteFirebaseAccount()
        XCTAssertEqual(ann.sync.route, .off)
        XCTAssertEqual(ann.sync.firebase?.uid, "")
        XCTAssertEqual(try ann.core.hosts(vaultId: nil).map(\.value.label), ["ann's"])
        eve.sync.syncNow()
        try await eve.sync.loadSessions()
        XCTAssertEqual(eve.sync.sessions.count, 1)
        XCTAssertEqual(eve.sync.route, .firebase)
    }

    func testStaysInStepThroughFirestore() async throws {
        try await startGoogle(rules: rules("firestore.rules").replacingOccurrences(of: "YOUR-ACCOUNT-ID", with: "ann"))
        defer { unsetenv("FIREBASE_TEST_ENDPOINTS") }

        let keychain = FakeServices.Shared()
        func device(_ name: String, _ k: FakeServices.Shared) async throws -> AppModel {
            let a = try app(name, services: FakeServices(name, k))
            a.sync.start()
            do { try await a.sync.use(.firebase); XCTFail("nobody signed in") } catch { XCTAssertEqual(error as? SyncProblem, .notSignedIn) }
            XCTAssertThrowsError(try a.sync.setFirebaseProject(plist: Data("<plist/>".utf8)))
            try a.sync.setFirebaseProject(plist: Data("""
                <?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>API_KEY</key><string>key</string><key>PROJECT_ID</key><string>demo-moor</string>
                <key>CLIENT_ID</key><string>1-a.apps.googleusercontent.com</string></dict></plist>
                """.utf8))
            XCTAssertEqual(a.sync.googleClient, "1-a.apps.googleusercontent.com")
            XCTAssertEqual(a.sync.firebase?.project.projectId, "demo-moor")
            XCTAssertEqual(a.sync.firebase?.uid, "")
            try await a.sync.signInToFirebase("ann")
            return a
        }
        func add(_ a: AppModel, _ label: String) throws {
            var h = blankHost()
            (h.label, h.address) = (label, "x.example")
            _ = try a.core.saveHost(vaultId: personal, id: nil, value: h)
            a.sync.changed()
        }
        func has(_ a: AppModel, _ labels: Set<String>) -> Bool { Set((try? a.core.hosts(vaultId: nil).map(\.value.label)) ?? []) == labels }

        let mac = try await device("mac", keychain)
        try add(mac, "one")
        try await mac.sync.use(.firebase)
        XCTAssertNotNil(mac.sync.newRecoveryKey)
        try await wait("the first") { mac.sync.phase == .upToDate }

        // The iPad has the key from the iCloud Keychain.
        let pad = try await device("ipad", keychain)
        try add(pad, "two")
        try await pad.sync.use(.firebase)
        XCTAssertNil(pad.sync.newRecoveryKey)
        try await wait("the second") { pad.sync.phase == .upToDate && has(pad, ["one", "two"]) }

        // One without that keychain asks, and the Mac lets it in with the code.
        let other = try await device("other", .init())
        try await other.sync.use(.firebase)
        try await wait("the lock") { other.sync.phase == .locked }
        let code = try await other.sync.askOtherDevices()
        try await wait("the request", 30) { mac.sync.syncNow(); return !mac.sync.waiting.isEmpty }
        let w = mac.sync.waiting[0]
        XCTAssertEqual(w.label, "other")
        try await mac.sync.answer(w, code: code)
        XCTAssertTrue(mac.sync.waiting.isEmpty)
        try await wait("the third", 30) { other.sync.phase == .upToDate && has(other, ["one", "two"]) }

        try await mac.sync.loadSessions()
        XCTAssertEqual(mac.sync.sessions.map(\.isThisDevice), [true, false, false])
        XCTAssertEqual(Set(mac.sync.sessions.map(\.about.label)), ["mac", "ipad", "other"])
        try await mac.sync.end(mac.sync.sessions.filter { $0.about.label == "other" }, erase: true)
        XCTAssertEqual(mac.sync.sessions.filter { $0.ended == nil }.count, 2)
        try await wait("the sign-out", 30) { other.sync.syncNow(); return other.sync.route == .off && has(other, []) }
        XCTAssertEqual(other.sync.firebase?.uid, "")
        XCTAssertTrue(other.messages.contains { $0.text.contains("erased") })
        try await mac.sync.loadSessions()
        XCTAssertTrue(mac.sync.sessions.contains { $0.about.label == "other" && $0.erased && $0.endedBy == "mac" })

        try await mac.sync.signOutOfFirebase()
        XCTAssertEqual(mac.sync.route, .off)
        XCTAssertTrue(has(mac, ["one", "two"]))
        try add(mac, "three")
        try await mac.sync.signInToFirebase("ann")
        try await mac.sync.use(.firebase)
        try await wait("the return", 30) { pad.sync.syncNow(); return has(pad, ["one", "two", "three"]) }

        try await pad.sync.eraseFirebase()
        XCTAssertEqual(pad.sync.route, .off)
        try add(mac, "four")
        try await wait("the end", 40) { mac.sync.syncNow(); return mac.sync.route == .off }
        XCTAssertTrue(has(mac, ["one", "two", "three", "four"]))
    }
}
