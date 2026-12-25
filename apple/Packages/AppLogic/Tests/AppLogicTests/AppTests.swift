import Foundation
import XCTest

@testable import AppLogic

final class AppTests: AppCase {
    func testPreferencesTravelFieldByField() throws {
        let a = try app()
        a.preferences.fontSize = 17
        a.preferences.shortcuts.set(nil, for: .lock)
        a.preferences.highlightRules[0].enabled = false
        a.preferences.cursor = .bar
        let again = Preferences.load(a.core)
        XCTAssertEqual(again, a.preferences)
        // Only what was touched is stored, so untouched settings can get better defaults later.
        XCTAssertNil(try a.core.preference(name: "accent"))
        // From a newer version, or damaged.
        try a.core.setPreference(name: "tabs", value: #"["floating"]"#)
        XCTAssertEqual(Preferences.load(a.core).tabs, .top)
        a.preferences.highlightRules.append(.init(name: "bad", pattern: "(", color: "1", ignoreCase: false, enabled: true))
        XCTAssertEqual(a.invalidRules, ["bad"])
        a.preferences.keepHistory = false
        XCTAssertEqual(try a.core.localPreference(name: "history"), "off")
    }

    func testTabsPanesAndBroadcast() async throws {
        let a = try app()
        let w = a.makeWindow()
        a.restoreTabs(in: w)
        let first = w.open(.local)
        let one = screen(first)
        try await wait("the first shell") { first.state == .connected }
        w.perform(.splitRight)
        let second = try XCTUnwrap(w.session)
        let two = screen(second)
        XCTAssertNotEqual(first.id, second.id)
        try await wait("the second shell") { second.state == .connected }
        let t = try XCTUnwrap(w.terminalTab)

        second.type(Data("echo only-$((1+1))\r".utf8))
        try await wait("only-2") { two.box.text.contains("only-2") }
        w.perform(.broadcast)
        second.type(Data("echo all-$((1+2))\r".utf8))
        try await wait("all-3") { one.box.text.contains("all-3") && two.box.text.contains("all-3") }
        XCTAssertFalse(one.box.text.contains("only-2"))
        t.excluded.insert(first.id)
        second.type(Data("echo some-$((1+3))\r".utf8))
        try await wait("some-4") { two.box.text.contains("some-4") }
        XCTAssertFalse(one.box.text.contains("some-4"))

        var s = blankSnippet()
        (s.label, s.script) = ("greet", "echo hi-{{name:you}}\necho bye-{{name}}-$((3+4))")
        let id = try a.core.saveSnippet(vaultId: personal, id: nil, value: s)
        a.library.refresh([.snippet])
        a.start(snippet: a.library.snippets.first { $0.id == id }!, in: w, target: .panes)
        let r = try XCTUnwrap(w.snippetRequest, "a variable needs a value")
        XCTAssertEqual(r.values, ["name": "you"])
        r.values["name"] = "ann"
        a.run(r, in: w)
        try await wait("the snippet") { one.box.text.contains("bye-ann-7") && two.box.text.contains("bye-ann-7") }

        w.perform(.paneLeft)
        XCTAssertEqual(t.active, first.id)
        w.perform(.focusMode)
        XCTAssertTrue(first.isVisible && !second.isVisible)
        second.type(Data("sleep 0.2; echo out\r".utf8))
        try await wait("unread output") { second.dot == .unread }
        w.activate(second.id)
        XCTAssertEqual(second.dot, .none)
        w.detach(second.id)
        XCTAssertEqual(w.tabs.count, 2)
        XCTAssertEqual(t.sessions.count, 1)
        XCTAssertFalse(t.broadcast)
        w.merge(tab: w.selected!, into: t.id, beside: first.id, .vertical, before: true)
        XCTAssertEqual(w.tabs.count, 1)
        XCTAssertEqual(t.ordered.map(\.id), [second.id, first.id])

        for _ in 0..<20 { w.split(.horizontal) }
        XCTAssertEqual(t.sessions.count, 16)
        first.type(Data("sleep 30\r".utf8))
        try await wait("the command") { first.running?.command == "sleep 30" }
        w.closePane(first.id)
        XCTAssertEqual(w.closing, first.id)
        w.closeAnyway()
        XCTAssertEqual(t.sessions.count, 15)
        try await wait("the other command") { second.running == nil }
        w.closeTab(t.id)
        XCTAssertTrue(w.tabs.isEmpty)
        XCTAssertNil(w.selected)
        w.perform(.reopenTab)
        XCTAssertEqual(w.tabs.count, 1)
    }

    func testTerminalsHaveColours() throws {
        let a = try app()
        let w = a.makeWindow()
        for _ in 0..<7 { w.open(.local) }
        let tabs = w.tabs.compactMap(\.terminal)
        XCTAssertEqual(Set(tabs.map { a.color(of: $0) }).count, 7)
        let gone = a.color(of: tabs[2])
        w.closeTab(tabs[2].id, asking: false)
        XCTAssertEqual(a.color(of: w.open(.local)), gone)
        var h = blankHost()
        (h.address, h.settings.colorTag) = ("127.0.0.1", "#94A5AD")
        let id = try a.core.saveHost(vaultId: personal, id: nil, value: h)
        a.library.refresh([.host])
        w.openHost(id)
        let t = try XCTUnwrap(w.terminalTab)
        XCTAssertEqual(a.color(of: t), "#94A5AD")
        t.color = "#EF7681"
        XCTAssertEqual(a.color(of: t), "#EF7681")
        a.preferences.colorTabs = false
        XCTAssertNil(a.color(of: tabs[0]))
        XCTAssertEqual(a.color(of: t), "#EF7681")
    }

    func testTabsAndWorkspacesComeBack() async throws {
        do {
            let a = try app()
            let w = a.makeWindow()
            a.restoreTabs(in: w)
            let s = w.open(.local, start: .init(directory: "/usr"), name: "one")
            w.split(.vertical, source: .local)
            w.terminalTab?.name = "pair"
            w.terminalTab?.pinned = true
            try await wait("shells") { w.terminalTab!.ordered.allSatisfy { $0.state == .connected } }
            try await wait("the folder") { s.directory == "/usr" }
            s.type(Data("cd /usr/lib\r".utf8))
            try await wait("the other folder") { s.directory == "/usr/lib" }
            w.saveWorkspace(name: "pair")
            a.resignedActive()
            w.closeAll()
        }
        // `closeAll` saved an empty list for the next start; what counts is the state while in use.
        let b = try app()
        let w = b.makeWindow()
        let saved = try XCTUnwrap(b.library.workspaces.first)
        XCTAssertEqual(saved.value.panes.map(\.workingDirectory), ["/usr/lib", nil].map { $0 ?? saved.value.panes[1].workingDirectory })
        b.restoreTabs(in: w)
        w.open(saved.value, id: saved.id)
        let t = try XCTUnwrap(w.terminalTab)
        XCTAssertEqual(t.ordered.map(\.name), ["one", ""])
        try await wait("the folder again") { t.ordered[0].directory == "/usr/lib" }
        w.saveWorkspace(name: "again")
        XCTAssertEqual(b.library.workspaces.count, 1)
        b.resignedActive()
        let stored = try XCTUnwrap(try b.core.localPreference(name: "tabs"))
        w.closeAll()
        try b.core.setLocalPreference(name: "tabs", value: stored)

        let c = try app()
        let x = c.makeWindow()
        c.restoreTabs(in: x)
        XCTAssertEqual(x.tabs.map(\.title), ["again"])
        XCTAssertEqual(x.terminalTab?.ordered.count, 2)
    }

    func testPaletteAndQuickConnect() throws {
        let a = try app()
        let w = a.makeWindow()
        var g = blankGroup()
        g.label = "Production"
        let group = try a.core.saveGroup(vaultId: personal, id: nil, value: g)
        g.label = "Berlin"
        g.parentId = group
        let sub = try a.core.saveGroup(vaultId: personal, id: nil, value: g)
        for (n, address, tags, inGroup) in [("web-1", "10.0.0.1", ["web", "eu"], sub), ("db", "10.0.0.2", ["eu"], group), ("", "lonely.example.com", ["web"], nil)] as [(String, String, [String], String?)] {
            var h = blankHost()
            (h.label, h.address, h.tags, h.groupId) = (n, address, tags, inGroup)
            _ = try a.core.saveHost(vaultId: personal, id: nil, value: h)
        }
        a.library.refresh([.host, .group])
        let lib = a.library
        XCTAssertEqual(lib.tags, ["eu", "web"])
        XCTAssertEqual(lib.hosts(in: nil).map(\.value.title), ["lonely.example.com"])
        XCTAssertEqual(lib.hosts(in: nil, tags: ["web", "eu"]).map(\.value.title), ["web-1"])
        XCTAssertEqual(lib.hosts(in: nil, search: "berlin").map(\.value.title), ["web-1"])
        XCTAssertEqual(Set(lib.hosts(under: group).map(\.value.title)), ["web-1", "db"])
        XCTAssertFalse(lib.canMove(group: group, into: sub))
        XCTAssertTrue(lib.canMove(group: sub, into: nil))
        a.delete(tag: "eu")
        XCTAssertEqual(lib.tags, ["web"])

        XCTAssertEqual(w.palette("").filter { $0.group == .host }.map(\.title), ["db", "lonely.example.com", "web-1"], "all hosts, also those never used")
        XCTAssertEqual(w.palette("web").first?.title, "web-1")
        XCTAssertEqual(w.palette("lonely").first?.title, "lonely.example.com")
        XCTAssertEqual(w.palette("root@new.example.com").first?.title, "Connect to root@new.example.com")
        XCTAssertFalse(w.palette("10.0.0.1").contains { $0.group == .connect }, "it is saved already")
        XCTAssertTrue(w.palette("setti").contains { $0.title == "Settings…" })
        XCTAssertFalse(w.palette("split").contains { $0.group == .action }, "there is no terminal to split")
        w.connect(QuickTarget("ann@192.0.2.9:2200")!)
        let h = try XCTUnwrap(w.session?.hostId.flatMap { a.library.host($0) })
        XCTAssertEqual([h.value.address, h.value.settings.username, h.value.settings.port.map { "\($0)" }], ["192.0.2.9", "ann", "2200"])
        XCTAssertEqual(w.tabs.count, 1)
        XCTAssertEqual(w.palette("").filter { $0.group == .host }.count, 4)
    }

    func testAppLock() async throws {
        let s = FakeServices("mac")
        let a = try app(services: s)
        a.lock.settings.enabled = true
        a.lock.settings.delay = 0
        a.lock.setPin("4821")
        a.resignedActive()
        XCTAssertTrue(a.lock.isCovered)
        a.becameActive()
        XCTAssertTrue(a.lock.isLocked && !a.lock.isCovered)
        for _ in 0..<5 { XCTAssertFalse(a.lock.unlock(pin: "0000")) }
        XCTAssertFalse(a.lock.unlock(pin: "4821"), "too many tries: wait first")
        // Starting again does not help.
        let b = try app(services: s)
        XCTAssertTrue(b.lock.isLocked)
        XCTAssertFalse(b.lock.unlock(pin: "4821"))
        s.identity = false
        await b.lock.unlockWithBiometrics()
        XCTAssertTrue(b.lock.isLocked)
        s.identity = true
        await b.lock.unlockWithBiometrics()
        XCTAssertFalse(b.lock.isLocked)
        b.lock.lock()
        XCTAssertTrue(b.lock.unlock(pin: "4821"))
        XCTAssertFalse(s.secrets["pin"]!.range(of: Data("4821".utf8)) != nil)
    }

    func testLogPlaysBack() async throws {
        let a = try app()
        let w = a.makeWindow()
        let s = w.open(.local)
        try await wait("the shell") { s.state == .connected }
        XCTAssertTrue(s.isRecording, "every terminal is logged by itself")
        s.type(Data("echo rec-$((3*3))\r".utf8))
        let x = screen(s)
        try await wait("output") { x.box.text.contains("rec-9") }
        try await wait("the log") { a.library.logs.count == 1 }
        s.toggleRecording()
        XCTAssertFalse(s.isRecording)
        let e = a.library.logs[0]
        w.openLog(e)
        w.openLog(e)
        XCTAssertEqual(w.tabs.count, 2)
        XCTAssertEqual(w.tab?.log?.entry.id, e.id)
        let p = LogPlayer(e, data: try a.core.readLog(vaultId: e.vaultId, id: e.id))
        var shown = Data()
        p.onOutput = { shown += $0 }
        p.onReset = { shown = Data() }
        p.playing = true
        p.advance(0.001)
        XCTAssertGreaterThan(p.position, 0)
        while p.playing { p.advance(0.1) }
        XCTAssertTrue(String(decoding: shown, as: UTF8.self).contains("rec-9"))
        p.seek(0)
        XCTAssertTrue(shown.isEmpty)
        p.seek(1)
        XCTAssertEqual(shown.count, p.size)
    }
}
