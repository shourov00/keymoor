import Foundation

public enum BarKey: Codable, Hashable, Sendable {
    case escape, tab, control, option, left, right, up, down, home, end, pageUp, pageDown, insert, delete, enter
    case function(Int)
    case text(String)
    case controlLetter(String)
    case paste, password, snippets, history, assistant, hideKeyboard, upload

    public var label: String {
        switch self {
        case .escape: "esc"
        case .tab: "tab"
        case .control: "ctrl"
        case .option: "alt"
        case .left: "←"
        case .right: "→"
        case .up: "↑"
        case .down: "↓"
        case .home: "home"
        case .end: "end"
        case .pageUp: "pgup"
        case .pageDown: "pgdn"
        case .insert: "ins"
        case .delete: "del"
        case .enter: "enter"
        case .function(let n): "F\(n)"
        case .text(let t): t
        case .controlLetter(let l): "^" + l.uppercased()
        case .paste: "Paste"
        case .password: "Password"
        case .snippets: "Snippets"
        case .history: "History"
        case .assistant: "Describe a command"
        case .hideKeyboard: "Hide keyboard"
        case .upload: "Upload a file"
        }
    }
    public var symbol: String? {
        switch self {
        case .paste: "doc.on.clipboard"
        case .password: "key.fill"
        case .snippets: "curlybraces"
        case .history: "clock.arrow.circlepath"
        case .assistant: "sparkles"
        case .hideKeyboard: "keyboard.chevron.compact.down"
        case .upload: "paperclip"
        case .left: "arrow.left"
        case .right: "arrow.right"
        case .up: "arrow.up"
        case .down: "arrow.down"
        default: nil
        }
    }
    public var repeats: Bool {
        switch self {
        case .left, .right, .up, .down, .pageUp, .pageDown, .delete: true
        default: false
        }
    }

    /// What the terminal gets. `application` is the cursor key mode the program asked for.
    public func bytes(application: Bool = false, control: Bool = false, option: Bool = false) -> [UInt8]? {
        let modifier = 1 + (option ? 2 : 0) + (control ? 4 : 0)
        func cursor(_ c: String) -> [UInt8] {
            if modifier > 1 { return Array("\u{1b}[1;\(modifier)\(c)".utf8) }
            return Array((application ? "\u{1b}O" : "\u{1b}[").utf8) + Array(c.utf8)
        }
        func tilde(_ n: Int) -> [UInt8] { Array((modifier > 1 ? "\u{1b}[\(n);\(modifier)~" : "\u{1b}[\(n)~").utf8) }
        let meta: [UInt8] = option ? [0x1b] : []
        switch self {
        case .escape: return [0x1b]
        case .tab: return [0x09]
        case .enter: return meta + [0x0d]
        case .left: return cursor("D")
        case .right: return cursor("C")
        case .up: return cursor("A")
        case .down: return cursor("B")
        case .home: return cursor("H")
        case .end: return cursor("F")
        case .pageUp: return tilde(5)
        case .pageDown: return tilde(6)
        case .insert: return tilde(2)
        case .delete: return tilde(3)
        case .function(let n):
            if (1...4).contains(n) {
                let c = ["P", "Q", "R", "S"][n - 1]
                return Array((modifier > 1 ? "\u{1b}[1;\(modifier)\(c)" : "\u{1b}O\(c)").utf8)
            }
            guard let code = [5: 15, 6: 17, 7: 18, 8: 19, 9: 20, 10: 21, 11: 23, 12: 24][n] else { return nil }
            return tilde(code)
        case .text(let t): return meta + (control ? Self.controlled(t) ?? Array(t.utf8) : Array(t.utf8))
        case .controlLetter(let l): return meta + (Self.controlled(l) ?? [])
        default: return nil
        }
    }
    static func controlled(_ t: String) -> [UInt8]? {
        guard t.utf8.count == 1, let c = t.lowercased().utf8.first else { return nil }
        switch c {
        case 0x61...0x7a: return [c - 0x60]
        case 0x40, 0x20: return [0]
        case 0x5b...0x5f: return [c - 0x40]
        case 0x2f: return [0x1f]
        case 0x3f: return [0x7f]
        default: return nil
        }
    }
}

public struct BarGroup: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var title: String
    public var keys: [BarKey]
    public var hidden = false
    public init(id: String = UUID().uuidString, title: String, keys: [BarKey]) { (self.id, self.title, self.keys) = (id, title, keys) }

    public static let standard: [BarGroup] = [
        .init(id: "main", title: "Main", keys: [.escape, .tab, .control, .option]),
        .init(id: "arrows", title: "Arrows", keys: [.left, .down, .up, .right]),
        .init(id: "actions", title: "Actions", keys: [.password, .paste, .snippets, .history, .assistant, .upload]),
        .init(id: "symbols", title: "Symbols", keys: ["|", "/", "~", "-", "_", "$", "&", "*", "\\", ":", ";", "<", ">", "`"].map(BarKey.text)),
        .init(id: "control", title: "Control", keys: ["c", "d", "z", "r", "l", "a", "e", "w", "u"].map(BarKey.controlLetter)),
        .init(id: "navigation", title: "Navigation", keys: [.home, .end, .pageUp, .pageDown, .insert, .delete]),
        .init(id: "function", title: "Function keys", keys: (1...12).map(BarKey.function)),
        .init(id: "keyboard", title: "Keyboard", keys: [.hideKeyboard]),
    ]
}
