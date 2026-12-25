import Foundation
import XCTest

@testable import AppLogic

@MainActor
final class FakeCloud: CloudSync {
    @MainActor final class Store {
        var records: [String: (blob: Data?, version: Int)] = [:]
        var version = 0
        var devices: [FakeCloud] = []
    }
    let store: Store
    var available = true
    private var vault = "", core: Core?, report: ((Result<Void, Error>) -> Void)?, seen = 0
    init(_ s: Store) { store = s; s.devices.append(self) }
    func isAvailable() async -> Bool { available }
    func start(vault: String, core: Core, report: @escaping @MainActor (Result<Void, Error>) -> Void) {
        (self.vault, self.core, self.report) = (vault, core, report)
        Task { self.syncNow() }
    }
    func stop() { core = nil }
    func push() { syncNow() }
    func syncNow() {
        guard let core else { return }
        do {
            for (id, r) in store.records.filter({ $0.value.version > seen }).sorted(by: { $0.value.version < $1.value.version }) {
                if let b = r.blob { _ = try core.applyRemote(vaultId: vault, id: id, blob: b, tag: nil) } else { try core.applyRemoteDeletion(vaultId: vault, id: id) }
            }
            seen = store.version
            var sent = false
            for r in try core.pendingRecords(vaultId: vault, limit: 1000) {
                store.version += 1
                store.records[r.id] = (r.blob, store.version)
                try core.markSent(vaultId: vault, id: r.id, revision: r.revision, tag: nil)
                sent = true
            }
            seen = store.version
            report?(.success(()))
            if sent { for d in store.devices where d !== self { Task { d.syncNow() } } }
        } catch { report?(.failure(error)) }
    }
}

final class ServerTests: AppCase {
    func testICloudBetweenTwoDevices() async throws {
        let store = FakeCloud.Store(), keychain = FakeServices.Shared()
        let macServices = FakeServices("mac", keychain), padServices = FakeServices("pad", keychain)
        let (macCloud, padCloud) = (FakeCloud(store), FakeCloud(store))
        let mac = try app("mac", services: macServices, cloud: macCloud), pad = try app("pad", services: padServices, cloud: padCloud)
        mac.start()
        pad.start()
        var h = blankHost()
        h.label = "from the mac"
        _ = try mac.core.saveHost(vaultId: personal, id: nil, value: h)
        h.label = "from the pad"
        let id = try pad.core.saveHost(vaultId: personal, id: nil, value: h)

        padCloud.available = false
        do { try await pad.sync.use(.iCloud); XCTFail("there is no iCloud account") } catch { XCTAssertTrue(error is SyncProblem) }
        padCloud.available = true
        try await mac.sync.use(.iCloud)
        try await wait("the first device") { mac.sync.phase == .upToDate }
        XCTAssertNotNil(mac.sync.newRecoveryKey)
        // The second finds the vault's key in the iCloud Keychain; both keep what they had.
        try await pad.sync.use(.iCloud)
        try await wait("both hosts") { pad.library.hosts.count == 2 && mac.library.hosts.count == 2 && pad.sync.phase == .upToDate }
        XCTAssertNil(pad.sync.newRecoveryKey, "the first device's key counts")

        mac.preferences.fontSize = 21
        try await wait("the font size") { pad.preferences.fontSize == 21 }
        try pad.core.delete(vaultId: personal, id: id, withContents: false)
        try await wait("the deletion") { mac.library.hosts.map(\.value.label) == ["from the mac"] }

        // A device without the Keychain needs the recovery key.
        let third = try app("third", services: FakeServices("third"), cloud: FakeCloud(store))
        third.start()
        try await third.sync.use(.iCloud)
        try await wait("the lock") { third.sync.phase == .locked }
        XCTAssertThrowsError(try third.sync.unlock(personal, recoveryKey: "wrong"))
        try third.sync.unlock(personal, recoveryKey: mac.sync.newRecoveryKey!)
        try await wait("the host") { third.library.hosts.count == 1 && third.preferences.fontSize == 21 }
        XCTAssertFalse(store.records.values.contains { $0.blob?.range(of: Data("from the mac".utf8)) != nil })
        try await mac.sync.use(.off)
        mac.preferences.fontSize = 9
        try await Task.sleep(for: .milliseconds(900))
        XCTAssertEqual(pad.preferences.fontSize, 21)
    }

    func testOwnServerWithoutICloud() async throws {
        let port = freePort()
        let db = folder.appendingPathComponent("server.db").path
        let program = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../../../core/target/debug/server").standardized.path
        guard FileManager.default.isExecutableFile(atPath: program) else { throw XCTSkip("the server is not built") }
        try run(program, [], environment: ["DATABASE": db, "LISTEN": "127.0.0.1:\(port)", "GOOGLE_AUDIENCES": "x", "PATH": "/usr/bin:/bin"], wait: false)
        try await waitForPort(port)
        // Signing in needs Google or Apple; the server's own tests do that with a stand-in.
        let script = "import sqlite3,hashlib,sys;d=sqlite3.connect(sys.argv[1]);d.execute('insert into accounts values(1,0)');[d.execute('insert into sessions(token,account,device,created,used) values(?,1,?,strftime(\"%s\"),strftime(\"%s\"))',(hashlib.sha256(t.encode()).hexdigest(),t)) for t in ('mac','pad')];d.commit()"
        try run("/usr/bin/env", ["python3", "-c", script, db])
        let url = URL(string: "http://127.0.0.1:\(port)")!
        let keychain = FakeServices.Shared()
        func device(_ n: String) throws -> AppModel {
            let s = FakeServices(n, keychain)
            s.secrets["account-token"] = Data(n.utf8)
            let a = try app(n, services: s, server: url)
            a.start()
            return a
        }
        let mac = try device("mac"), pad = try device("pad")
        XCTAssertTrue(mac.account.signedIn)
        try await mac.sync.use(.server)
        try await wait("the first device") { mac.sync.phase == .upToDate }
        try await pad.sync.use(.server)
        try await wait("the second device") { pad.sync.phase == .upToDate }
        for i in 0..<3 {
            let start = Date()
            mac.preferences.fontSize = 20 + Double(i)
            try await wait("change \(i)") { pad.preferences.fontSize == 20 + Double(i) }
            XCTAssertLessThan(Date().timeIntervalSince(start), 3)
        }
        try await stop(processes[0])
        pad.preferences.fontSize = 30
        try await wait("noticing") { pad.sync.phase == .offline }
        try run(program, [], environment: ["DATABASE": db, "LISTEN": "127.0.0.1:\(port)", "GOOGLE_AUDIENCES": "x", "PATH": "/usr/bin:/bin"], wait: false)
        try await waitForPort(port)
        pad.sync.syncNow()
        mac.sync.syncNow()
        try await wait("catching up", 30) { mac.preferences.fontSize == 30 }
        let list = try await mac.core.account().sessions
        try await mac.account.end(try XCTUnwrap(list.first { !$0.current }))
        pad.preferences.fontSize = 31
        try await wait("the sign-out") { !pad.account.signedIn && pad.account.mustSignInAgain }
    }

    func testARealHost() async throws {
        let a = try app()
        let w = a.makeWindow()
        let host = try await sshHost(a)
        let s = w.openHost(host)
        let x = screen(s)
        try await wait("the question") { a.prompts.question(for: s.id) != nil }
        a.prompts.answer(a.prompts.question(for: s.id)!, .cancel)
        try await wait("the refusal") { s.state.isOver }
        s.reconnect()
        try await wait("the question again") { a.prompts.question(for: s.id) != nil }
        guard case .hostKey(let info) = a.prompts.question(for: s.id)!.kind else { return XCTFail() }
        XCTAssertTrue(info.fingerprint.hasPrefix("SHA256:"))
        a.prompts.answer(a.prompts.question(for: s.id)!, .yes)
        try await wait("the login") { s.state == .connected }
        XCTAssertEqual(a.library.recent.map(\.hostId), [host])
        XCTAssertTrue(a.prompts.open.isEmpty)
        XCTAssertEqual(a.library.knownHosts.count, 1)

        s.type(Data("cd /usr/share\r".utf8))
        try await wait("the folder") { s.directory == "/usr/share" }
        w.perform(.splitDown)
        let other = w.session!
        try await wait("the split") { other.directory == "/usr/share" }
        XCTAssertFalse(x.box.text.isEmpty)

        s.type(Data("echo remember-me\r".utf8))
        try await wait("history") { ((try? a.core.searchCommands(hostId: host, query: "remember", limit: 5)) ?? []).count == 1 }
        s.type(Data("echo rem".utf8))
        try await wait("a suggestion") { s.suggestions.contains { $0.title.contains("remember-me") } }
        s.moveSuggestion(1)
        XCTAssertEqual(s.chosenSuggestion, 0)
        s.accept(s.suggestions.first { $0.title.contains("remember-me") }!, run: true)
        try await wait("its output") { x.box.text.components(separatedBy: "\u{07}remember-me\r\n").count == 3 }

        a.run("echo out-$((2+3)); exit 4", label: "test", on: [host], in: w)
        let run = try XCTUnwrap(w.hostRun)
        try await wait("the answer") { !run.isRunning }
        XCTAssertEqual(run.results[host], .done(.init(code: 4, text: "out-5\n")))
        XCTAssertEqual(run.failures, 1)

        w.openFiles(host: host)
        let f = try XCTUnwrap(w.tab?.files)
        let remoteHome = folder.appendingPathComponent("remote")
        try FileManager.default.createDirectory(at: remoteHome, withIntermediateDirectories: true)
        try await wait("both sides") { f.left.path == a.localStart.path && !f.right.path.isEmpty }
        f.right.open(remoteHome.path)
        try await wait("the folder") { f.right.path == remoteHome.path }
        try Data(repeating: 65, count: 3_000_000).write(to: a.localStart.appendingPathComponent("big.bin"))
        try "hidden".write(to: a.localStart.appendingPathComponent(".secret"), atomically: true, encoding: .utf8)
        f.left.reload()
        try await wait("the file") { f.left.shown.map(\.name) == ["big.bin"] }
        a.transfers.copy(f.left.shown, from: f.left, to: f.right)
        try await wait("the copy") { a.transfers.items.last?.state == .done && f.right.shown.map(\.name) == ["big.bin"] }
        XCTAssertEqual(f.right.shown[0].size, 3_000_000)
        a.transfers.copy(f.left.shown, from: f.left, to: f.right)
        try await wait("the conflict") { a.transfers.items.last?.question != nil }
        a.transfers.answer(a.transfers.items.last!, .keepBoth, forAll: true)
        try await wait("both copies") { f.right.shown.count == 2 }
        f.right.makeFolder("sub")
        try await wait("the new folder") { f.right.shown.first?.name == "sub" }
        f.right.rename(f.right.shown[1], to: "sub")
        try await wait("the complaint") { a.messages.last?.text.contains("already there") == true }
        let note = remoteHome.appendingPathComponent("note.txt")
        try "one".write(to: note, atomically: true, encoding: .utf8)
        f.right.reload()
        try await wait("the note") { f.right.shown.contains { $0.name == "note.txt" } }
        let e = try await RemoteEdit.open(f.right.shown.first { $0.name == "note.txt" }!, f.right.remote!)
        e.text = "two"
        XCTAssertTrue(e.isChanged)
        let saved = try await e.save()
        XCTAssertTrue(saved && !e.isChanged)
        XCTAssertEqual(try String(contentsOf: note, encoding: .utf8), "two")
        try FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSince1970: 1_000_000)], ofItemAtPath: note.path)
        e.text = "three"
        let blind = try await e.save()
        XCTAssertFalse(blind)
        let forced = try await e.save(force: true)
        XCTAssertTrue(forced)
        f.right.delete(f.right.shown.filter { $0.name != "note.txt" })
        try await wait("the deletion") { f.right.shown.map(\.name) == ["note.txt"] }

        var r = blankPortRule()
        (r.label, r.kind, r.hostId, r.bindAddress, r.bindPort) = ("proxy", .dynamic, host, "127.0.0.1", 0)
        let rule = try a.core.savePortRule(vaultId: personal, id: nil, value: r)
        a.library.refresh([.portRule])
        a.tunnels.start(rule)
        try await wait("the tunnel") { a.tunnels.active == 1 }
        r.bindPort = freePort()
        _ = try a.core.savePortRule(vaultId: personal, id: rule, value: r)
        try await wait("the new port") { a.tunnels.running[rule]?.state == .active(port: r.bindPort) }
        a.tunnels.stop(rule)
        a.tunnels.startAutomatic()
        XCTAssertTrue(a.tunnels.running.isEmpty)
        r.autoStart = true
        _ = try a.core.savePortRule(vaultId: personal, id: rule, value: r)
        a.library.refresh([.portRule])
        a.tunnels.startAutomatic()
        try await wait("the automatic start") { a.tunnels.active == 1 }
        try a.core.delete(vaultId: personal, id: rule, withContents: false)
        try await wait("the end") { a.tunnels.running.isEmpty }

        var g = blankGroup()
        g.label = "lab"
        let group = try a.core.saveGroup(vaultId: personal, id: nil, value: g)
        var h = try XCTUnwrap(a.core.host(id: host)).value
        h.groupId = group
        _ = try a.core.saveHost(vaultId: personal, id: host, value: h)
        h.label = "twin"
        _ = try a.core.saveHost(vaultId: personal, id: nil, value: h)
        a.library.refresh([.host, .group])
        w.openHosts(a.library.hosts(under: group).map(\.id), name: "lab")
        let both = try XCTUnwrap(w.terminalTab)
        XCTAssertEqual([both.ordered.count, both.name == "lab" ? 1 : 0], [2, 1])
        try await wait("both logins") { both.ordered.allSatisfy { $0.state == .connected } }
    }
}
