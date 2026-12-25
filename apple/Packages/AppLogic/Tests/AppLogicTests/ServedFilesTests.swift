import Foundation
import XCTest

@testable import AppLogic

final class ServedFilesTests: AppCase {
    private let key = Data(repeating: 9, count: 32)
    private let quiet: @Sendable (Double) -> Void = { _ in }

    func testServingAHost() async throws {
        let a = try app()
        let host = try await sshHost(a)
        let start = folder.appendingPathComponent("remote"), vault = folder.appendingPathComponent("served"), ids = folder.appendingPathComponent("ids")
        try FileManager.default.createDirectory(at: start.appendingPathComponent("docs"), withIntermediateDirectories: true)
        try "hello".write(to: start.appendingPathComponent("a.txt"), atomically: true, encoding: .utf8)
        try FileManager.default.createSymbolicLink(at: start.appendingPathComponent("link"), withDestinationURL: start.appendingPathComponent("a.txt"))
        try FileManager.default.createSymbolicLink(at: start.appendingPathComponent("nowhere"), withDestinationURL: start.appendingPathComponent("gone"))
        var g = blankGroup()
        (g.label, g.settings.sftpPath) = ("lab", start.path)
        let group = try a.core.saveGroup(vaultId: personal, id: nil, value: g)
        var h = try XCTUnwrap(a.core.host(id: host)).value
        h.groupId = group
        _ = try a.core.saveHost(vaultId: personal, id: host, value: h)
        var other = blankHost()
        (other.label, other.address, other.settings.password) = ("private", "192.0.2.77", "do-not-share")
        let hidden = try a.core.saveHost(vaultId: personal, id: nil, value: other)
        XCTAssertNil(try ServedVault.obstacle(host, a.core))

        // The host key is not known yet, and nobody is there to accept it.
        try ServedVault.write(ServedVault.contents([host], from: a.core), to: vault, key: key)
        let s = ServedFiles(host: host, vault: vault, key: key, ids: ids)
        do { _ = try await s.children(ServedItem.root); XCTFail("unknown host key") } catch ServedProblem.login {}
        let w = a.makeWindow(), t = w.openHost(host)
        try await wait("the question") { a.prompts.question(for: t.id) != nil }
        a.prompts.answer(a.prompts.question(for: t.id)!, .yes)
        try await wait("the login") { t.state == .connected }
        try ServedVault.write(ServedVault.contents([host], from: a.core), to: vault, key: key)
        do {
            let small = try ServedVault.open(vault, key: key)
            XCTAssertEqual(try small.hosts(vaultId: nil).map(\.id), [host])
            XCTAssertNil(try small.host(id: hidden))
        }
        XCTAssertThrowsError(try ServedVault.open(vault, key: Data(repeating: 1, count: 32)))
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: vault.path).filter { $0.hasSuffix(".db") }.count, 1)

        // The same object notices the new vault.
        let list = try await s.children(ServedItem.root)
        XCTAssertEqual(list.map(\.name).sorted(), ["a.txt", "docs", "link"])
        XCTAssertEqual(list.first { $0.name == "link" }?.size, 5)
        let text = try XCTUnwrap(list.first { $0.name == "a.txt" }), docs = try XCTUnwrap(list.first { $0.name == "docs" })
        XCTAssertTrue(docs.isFolder)
        let copy = folder.appendingPathComponent("copy")
        _ = try await s.fetch(text.id, to: copy, progress: quiet)
        XCTAssertEqual(try String(contentsOf: copy, encoding: .utf8), "hello")
        _ = try await s.fetch(list.first { $0.name == "link" }!.id, to: folder.appendingPathComponent("copy2"), progress: quiet)
        XCTAssertEqual(try String(contentsOf: folder.appendingPathComponent("copy2"), encoding: .utf8), "hello")

        try "one".write(to: copy, atomically: true, encoding: .utf8)
        let new = try await s.create("new ü.txt", in: docs.id, folder: false, file: copy, mayExist: false, progress: quiet)
        XCTAssertEqual(new.parent, docs.id)
        XCTAssertEqual(try String(contentsOf: start.appendingPathComponent("docs/new ü.txt"), encoding: .utf8), "one")
        do { _ = try await s.create("docs", in: ServedItem.root, folder: true, file: nil, mayExist: false, progress: quiet); XCTFail() } catch ServedProblem.exists(let e) { XCTAssertEqual(e.id, docs.id) }
        let same = try await s.create("docs", in: ServedItem.root, folder: true, file: nil, mayExist: true, progress: quiet)
        XCTAssertEqual(same.id, docs.id)

        let moved = try await s.move(docs.id, to: ServedItem.root, name: "papers")
        XCTAssertEqual(moved.id, docs.id)
        do { _ = try await s.move(text.id, to: ServedItem.root, name: "papers"); XCTFail() } catch ServedProblem.exists {}
        let again = ServedFiles(host: host, vault: vault, key: key, ids: ids)
        let inside = try await again.item(new.id)
        XCTAssertEqual(inside.name, "new ü.txt")
        XCTAssertTrue(FileManager.default.fileExists(atPath: start.appendingPathComponent("papers/new ü.txt").path))

        try "two!".write(to: copy, atomically: true, encoding: .utf8)
        let saved = try await again.replace(text.id, with: copy, base: text.content, progress: quiet)
        XCTAssertFalse(saved.keptBoth)
        XCTAssertEqual(try String(contentsOf: start.appendingPathComponent("a.txt"), encoding: .utf8), "two!")
        try "from someone else".write(to: start.appendingPathComponent("a.txt"), atomically: true, encoding: .utf8)
        try "mine".write(to: copy, atomically: true, encoding: .utf8)
        let both = try await again.replace(text.id, with: copy, base: saved.item.content, progress: quiet)
        XCTAssertTrue(both.keptBoth)
        XCTAssertEqual(try String(contentsOf: start.appendingPathComponent("a.txt"), encoding: .utf8), "from someone else")
        XCTAssertEqual(try String(contentsOf: start.appendingPathComponent("a (conflict).txt"), encoding: .utf8), "mine")

        _ = try await again.children(ServedItem.root)
        let nothing = try await again.changes()
        XCTAssertTrue(nothing.changed.isEmpty && nothing.gone.isEmpty)
        try "x".write(to: start.appendingPathComponent("b.txt"), atomically: true, encoding: .utf8)
        try "x".write(to: start.appendingPathComponent(".c.txt.0f3c21aa.part"), atomically: true, encoding: .utf8)
        try FileManager.default.removeItem(at: start.appendingPathComponent("link"))
        let news = try await again.changes()
        XCTAssertEqual(news.changed.map(\.name), ["b.txt"])
        XCTAssertEqual(news.gone, [list.first { $0.name == "link" }!.id])

        do { try await again.delete(docs.id, withContents: false); XCTFail() } catch ServedProblem.notEmpty {}
        try await again.delete(docs.id, withContents: true)
        XCTAssertFalse(FileManager.default.fileExists(atPath: start.appendingPathComponent("papers").path))
        try await again.delete(docs.id, withContents: true)
        do { _ = try await again.item(new.id); XCTFail() } catch ServedProblem.missing {}
        if ProcessInfo.processInfo.environment["BIG"] != nil {
            try run("/usr/bin/fallocate", ["-l", "1500M", start.appendingPathComponent("big").path], wait: false)
            try await Task.sleep(for: .seconds(1))
            let l = try await again.children(ServedItem.root)
            let job = Task { try await again.fetch(l.first { $0.name == "big" }!.id, to: folder.appendingPathComponent("bigcopy"), progress: { _ in }) }
            var peak = 0
            while !FileManager.default.fileExists(atPath: folder.appendingPathComponent("bigcopy").path) {
                let k = (try? String(contentsOfFile: "/proc/self/status", encoding: .utf8))?.split(separator: "\n").first { $0.hasPrefix("RssAnon") }?.split(whereSeparator: { !$0.isNumber }).first.flatMap { Int($0) } ?? 0
                peak = max(peak, k)
                try await Task.sleep(for: .milliseconds(20))
            }
            _ = try await job.value
            print("PEAK kB", peak)
        }
        print("MEMORY", (try? String(contentsOfFile: "/proc/self/status", encoding: .utf8))?.split(separator: "\n").filter { $0.hasPrefix("Rss") } ?? [])

        // A login that broke off is made again without anybody noticing.
        let server = processes[0].processIdentifier
        for login in try String(contentsOfFile: "/proc/\(server)/task/\(server)/children", encoding: .utf8).split(separator: " ").compactMap({ pid_t($0) }) { kill(login, SIGKILL) }
        let after = try await again.children(ServedItem.root)
        XCTAssertTrue(after.contains { $0.id == text.id })
        for p in processes { try await stop(p) }
        try ServedVault.write(ServedVault.contents([host], from: a.core), to: vault, key: key)
        do { _ = try await again.children(ServedItem.root); XCTFail("nothing is running") } catch ServedProblem.offline {}
    }

    func testHostsThatCannotBeServed() async throws {
        let a = try app()
        var h = blankHost()
        (h.label, h.address) = ("bare", "192.0.2.1")
        let bare = try a.core.saveHost(vaultId: personal, id: nil, value: h)
        XCTAssertTrue(try XCTUnwrap(ServedVault.obstacle(bare, a.core)).contains("Save a password"))
        var k = blankKey()
        (k.label, k.storage) = ("chip", .secureEnclave)
        h.settings.keyId = try a.core.saveKey(vaultId: personal, id: nil, value: k)
        _ = try a.core.saveHost(vaultId: personal, id: bare, value: h)
        XCTAssertTrue(try XCTUnwrap(ServedVault.obstacle(bare, a.core)).contains("only this app"))
        var behind = blankHost()
        (behind.label, behind.address, behind.settings.password, behind.settings.jumpHostIds) = ("behind", "192.0.2.2", "x", [bare])
        let b = try a.core.saveHost(vaultId: personal, id: nil, value: behind)
        XCTAssertTrue(try XCTUnwrap(ServedVault.obstacle(b, a.core)).hasPrefix("bare"))
    }
}
