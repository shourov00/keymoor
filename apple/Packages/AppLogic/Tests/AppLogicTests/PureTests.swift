import Foundation
import XCTest

@testable import AppLogic

final class PureTests: XCTestCase {
    typealias T = PaneTree<Int>

    func testPaneTree() {
        var t = T.leaf(0)
        t = t.inserting(1, beside: 0, .horizontal).inserting(2, beside: 1, .vertical)
        XCTAssertEqual(t.leaves, [0, 1, 2])
        let l = t.layout(in: .init(x: 0, y: 0, width: 210, height: 110), gap: 10)
        XCTAssertEqual(l.panes.map(\.frame), [.init(x: 0, y: 0, width: 100, height: 110), .init(x: 110, y: 0, width: 100, height: 50), .init(x: 110, y: 60, width: 100, height: 50)])
        XCTAssertEqual(l.dividers.map(\.path), [[true], []])
        XCTAssertEqual(t.neighbour(of: 0, .right), 1)
        XCTAssertEqual(t.neighbour(of: 2, .up), 1)
        XCTAssertEqual(t.neighbour(of: 2, .left), 0)
        XCTAssertNil(t.neighbour(of: 1, .right))
        let wide = t.settingRatio(0.8, at: []).settingRatio(5, at: [true])
        XCTAssertEqual(wide, .split(.horizontal, 0.8, .leaf(0), .split(.vertical, 0.92, .leaf(1), .leaf(2))))
        XCTAssertEqual(T(json: wide.json, count: 3), wide)
        XCTAssertNil(T(json: wide.json, count: 4))
        XCTAssertNil(T(json: #"{"axis":"horizontal","ratio":0.5,"parts":[{"pane":0},{"pane":0}]}"#, count: 2))
        XCTAssertEqual(t.removing(1), .split(.horizontal, 0.5, .leaf(0), .leaf(2)))
        XCTAssertNil(T.leaf(0).removing(0))
        XCTAssertEqual(t.swapping(0, 2).leaves, [2, 1, 0])
        let row = T.leaf(0).inserting(1, beside: 0, .horizontal).inserting(2, beside: 1, .horizontal).balanced()
        for p in row.layout(in: .init(x: 0, y: 0, width: 300, height: 1)).panes { XCTAssertEqual(p.frame.width, 100, accuracy: 0.001) }
        for n in 1...16 {
            let g = T.grid(Array(0..<n))!
            XCTAssertEqual(g.leaves, Array(0..<n))
            let f = g.layout(in: .init(x: 0, y: 0, width: 1600, height: 900)).panes.map(\.frame)
            XCTAssertEqual(f.reduce(0) { $0 + $1.width * $1.height }, 1600 * 900, accuracy: 1)
            XCTAssertGreaterThan(f.map(\.width).min()!, 390)
        }
    }

    func testShortcuts() {
        for p in Shortcuts.Preset.allCases {
            let d = Shortcuts.defaults(p)
            XCTAssertEqual(Set(d.values).count, d.count, "\(p) uses a shortcut twice")
            for (c, k) in d { XCTAssertTrue(k.isSafe, "\(c)") }
        }
        var s = Shortcuts()
        XCTAssertEqual(s[.palette]?.display, "⌘K")
        XCTAssertEqual(s.set(.init("t", .command), for: .palette), .newTab)
        XCTAssertEqual(s.command(for: .init("t", .command)), .palette)
        XCTAssertNil(s[.newTab])
        let back = try! JSONDecoder().decode(Shortcuts.self, from: JSONEncoder().encode(s))
        XCTAssertEqual(back, s)
        XCTAssertNil(back[.newTab])
        s.set(Shortcuts.defaults(.standard)[.palette], for: .palette)
        XCTAssertNil(s.changes[.palette] as Any?)
        XCTAssertFalse(KeyCombo("c", .control).isSafe)
    }

    func testKeyboardBar() {
        func s(_ b: [UInt8]?) -> String { String(decoding: b ?? [], as: UTF8.self) }
        XCTAssertEqual(s(BarKey.up.bytes()), "\u{1b}[A")
        XCTAssertEqual(s(BarKey.up.bytes(application: true)), "\u{1b}OA")
        XCTAssertEqual(s(BarKey.left.bytes(application: true, control: true)), "\u{1b}[1;5D")
        XCTAssertEqual(s(BarKey.function(1).bytes()), "\u{1b}OP")
        XCTAssertEqual(s(BarKey.function(5).bytes()), "\u{1b}[15~")
        XCTAssertEqual(s(BarKey.function(12).bytes(option: true)), "\u{1b}[24;3~")
        XCTAssertEqual(BarKey.controlLetter("c").bytes(), [3])
        XCTAssertEqual(BarKey.text("x").bytes(control: true, option: true), [0x1b, 0x18])
        XCTAssertEqual(s(BarKey.pageUp.bytes()), "\u{1b}[5~")
        XCTAssertNil(BarKey.paste.bytes())
        let all = BarGroup.standard
        XCTAssertEqual(try JSONDecoder().decode([BarGroup].self, from: JSONEncoder().encode(all)), all)
        XCTAssertEqual(Set(all.flatMap(\.keys)).count, all.flatMap(\.keys).count)
    }

    func testQuickTargets() {
        func t(_ s: String) -> String? {
            QuickTarget(s).map { "\($0.protocol) \($0.user ?? "-") \($0.address) \($0.port.map(String.init) ?? "-")" }
        }
        XCTAssertEqual(t("root@example.com"), "ssh root example.com -")
        XCTAssertEqual(t("ssh -p 2222 root@example.com"), "ssh root example.com 2222")
        XCTAssertEqual(t("ssh me@h -p2200"), "ssh me h 2200")
        XCTAssertEqual(t("10.0.0.1:22"), "ssh - 10.0.0.1 22")
        XCTAssertEqual(t("[fe80::1%en0]:2022"), "ssh - fe80::1%en0 2022")
        XCTAssertEqual(t("::1"), "ssh - ::1 -")
        XCTAssertEqual(t("ssh://ann@h:22/path"), "ssh ann h 22")
        XCTAssertEqual(t("telnet towel 23"), "telnet - towel 23")
        XCTAssertEqual(t("a@b@host"), "ssh a@b host -")
        for bad in ["", "ssh", "h:99999", "ssh -o ProxyCommand=x h", "http://x", "h;reboot", "@h", "h:0", "ssh h uptime"] { XCTAssertNil(t(bad), bad) }
    }

    func testFuzzy() {
        func best(_ q: String, _ l: [String]) -> String? { l.compactMap { t in Fuzzy.score(q, t).map { (t, $0) } }.max { $0.1 < $1.1 }?.0 }
        XCTAssertNil(Fuzzy.score("xyz", "example"))
        XCTAssertEqual(best("pdb", ["prod-db", "pdqb-x", "update-bar"]), "prod-db")
        XCTAssertEqual(best("db", ["old bed", "prod-db"]), "prod-db")
        XCTAssertEqual(best("web", ["cobweb", "web-1"]), "web-1")
        XCTAssertEqual(best("web1", ["web-10-backup", "web-1"]), "web-1")
        XCTAssertNotNil(Fuzzy.score("sr", "Split Right"))
        XCTAssertNotNil(Fuzzy.score("ß", "straße"))
    }
}
