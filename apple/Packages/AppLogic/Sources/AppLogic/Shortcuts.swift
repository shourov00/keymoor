import Foundation

public enum AppCommand: String, Codable, CaseIterable, Sendable, Identifiable {
    case palette, newTab, newLocalTerminal, closePane, closeTab, reopenTab
    case nextTab, previousTab, tab1, tab2, tab3, tab4, tab5, tab6, tab7, tab8, lastTab
    case splitRight, splitDown, nextPane, previousPane, paneLeft, paneRight, paneUp, paneDown, focusMode, broadcast, saveWorkspace
    case find, findNext, findPrevious, clear, selectOutput, previousPrompt, nextPrompt
    case biggerText, smallerText, normalText
    case snippets, history, suggestCommand, explainOutput, typePassword, uploadFile, openFiles, record, share, reconnect
    case sidePanel, settings, lock

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .palette: "Command Palette"
        case .newTab: "New Tab"
        case .newLocalTerminal: "New Local Terminal"
        case .closePane: "Close Pane"
        case .closeTab: "Close Tab"
        case .reopenTab: "Reopen Closed Tab"
        case .nextTab: "Next Tab"
        case .previousTab: "Previous Tab"
        case .tab1, .tab2, .tab3, .tab4, .tab5, .tab6, .tab7, .tab8: "Tab \(tabIndex! + 1)"
        case .lastTab: "Last Tab"
        case .splitRight: "Split Right"
        case .splitDown: "Split Down"
        case .nextPane: "Next Pane"
        case .previousPane: "Previous Pane"
        case .paneLeft: "Pane on the Left"
        case .paneRight: "Pane on the Right"
        case .paneUp: "Pane Above"
        case .paneDown: "Pane Below"
        case .focusMode: "Focus Mode"
        case .broadcast: "Type in All Panes"
        case .saveWorkspace: "Save Workspace…"
        case .find: "Find…"
        case .findNext: "Find Next"
        case .findPrevious: "Find Previous"
        case .clear: "Clear"
        case .selectOutput: "Select Last Output"
        case .previousPrompt: "Previous Prompt"
        case .nextPrompt: "Next Prompt"
        case .biggerText: "Bigger Text"
        case .smallerText: "Smaller Text"
        case .normalText: "Default Text Size"
        case .snippets: "Snippets"
        case .history: "Command History"
        case .suggestCommand: "Describe a Command…"
        case .explainOutput: "Explain Output"
        case .typePassword: "Type Saved Password"
        case .uploadFile: "Upload File and Paste Path…"
        case .openFiles: "Browse Files of This Host"
        case .record: "Log This Session"
        case .share: "Share Terminal…"
        case .reconnect: "Reconnect"
        case .sidePanel: "Side Panel"
        case .settings: "Settings…"
        case .lock: "Lock Now"
        }
    }
    public var tabIndex: Int? { [.tab1, .tab2, .tab3, .tab4, .tab5, .tab6, .tab7, .tab8].firstIndex(of: self) }
    public var needsTerminal: Bool {
        switch self {
        case .closePane, .splitRight, .splitDown, .nextPane, .previousPane, .paneLeft, .paneRight, .paneUp, .paneDown, .focusMode, .broadcast,
            .saveWorkspace, .find, .findNext, .findPrevious, .clear, .selectOutput, .previousPrompt, .nextPrompt, .snippets, .history, .suggestCommand,
            .explainOutput, .typePassword, .uploadFile, .openFiles, .record, .share, .reconnect, .sidePanel:
            true
        default: false
        }
    }
}

public struct KeyCombo: Codable, Hashable, Sendable {
    public struct Modifiers: OptionSet, Codable, Hashable, Sendable {
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }
        public static let command = Self(rawValue: 1)
        public static let shift = Self(rawValue: 2)
        public static let option = Self(rawValue: 4)
        public static let control = Self(rawValue: 8)
    }
    /// One character, or `left`, `right`, `up`, `down`, `return`, `tab`, `escape`, `space`, `delete`.
    public var key: String
    public var modifiers: Modifiers
    public init(_ key: String, _ modifiers: Modifiers) { (self.key, self.modifiers) = (key.lowercased(), modifiers) }

    public var display: String {
        let m = modifiers
        let names = ["left": "←", "right": "→", "up": "↑", "down": "↓", "return": "↩", "tab": "⇥", "escape": "⎋", "space": "Space", "delete": "⌫"]
        return (m.contains(.control) ? "⌃" : "") + (m.contains(.option) ? "⌥" : "") + (m.contains(.shift) ? "⇧" : "") + (m.contains(.command) ? "⌘" : "")
            + (names[key] ?? key.uppercased())
    }
    /// Without ⌘ a shortcut would take a key away from the programs in the terminal.
    public var isSafe: Bool { modifiers.contains(.command) || modifiers.isSuperset(of: [.control, .option]) || modifiers.isSuperset(of: [.control, .shift]) }
}

public struct Shortcuts: Codable, Equatable, Sendable {
    public enum Preset: String, Codable, CaseIterable, Sendable {
        case standard, iTerm, vim
        public var title: String {
            switch self {
            case .standard: "Standard"
            case .iTerm: "Like iTerm2"
            case .vim: "Panes with H J K L"
            }
        }
    }
    public var preset = Preset.standard
    /// `nil` inside means: no shortcut.
    public var changes: [AppCommand: KeyCombo?] = [:]
    public init() {}

    public static func defaults(_ preset: Preset) -> [AppCommand: KeyCombo] {
        var d: [AppCommand: KeyCombo] = [
            .palette: .init("k", .command), .newTab: .init("t", .command), .newLocalTerminal: .init("l", [.command, .shift]),
            .closePane: .init("w", .command), .closeTab: .init("w", [.command, .option]), .reopenTab: .init("t", [.command, .shift]),
            .nextTab: .init("]", [.command, .shift]), .previousTab: .init("[", [.command, .shift]),
            .tab1: .init("1", .command), .tab2: .init("2", .command), .tab3: .init("3", .command), .tab4: .init("4", .command),
            .tab5: .init("5", .command), .tab6: .init("6", .command), .tab7: .init("7", .command), .tab8: .init("8", .command), .lastTab: .init("9", .command),
            .splitRight: .init("d", .command), .splitDown: .init("d", [.command, .shift]), .nextPane: .init("]", .command), .previousPane: .init("[", .command),
            .paneLeft: .init("left", [.command, .option]), .paneRight: .init("right", [.command, .option]),
            .paneUp: .init("up", [.command, .option]), .paneDown: .init("down", [.command, .option]),
            .focusMode: .init("return", [.command, .shift]), .broadcast: .init("i", [.command, .shift]), .saveWorkspace: .init("s", [.command, .shift]),
            .find: .init("f", .command), .findNext: .init("g", .command), .findPrevious: .init("g", [.command, .shift]),
            .clear: .init("k", [.command, .shift]), .selectOutput: .init("a", [.command, .shift]),
            .previousPrompt: .init("up", [.command, .shift]), .nextPrompt: .init("down", [.command, .shift]),
            .biggerText: .init("+", .command), .smallerText: .init("-", .command), .normalText: .init("0", .command),
            .snippets: .init("e", [.command, .shift]), .history: .init("h", [.command, .shift]), .suggestCommand: .init("i", .command),
            .typePassword: .init("p", [.command, .option]), .uploadFile: .init("u", [.command, .shift]), .openFiles: .init("o", [.command, .shift]),
            .reconnect: .init("r", .command), .sidePanel: .init("j", .command), .settings: .init(",", .command), .lock: .init("l", [.command, .control]),
        ]
        switch preset {
        case .standard: break
        case .iTerm:
            d[.nextTab] = .init("right", .command)
            d[.previousTab] = .init("left", .command)
            d[.broadcast] = .init("i", [.command, .option])
            d[.palette] = .init("o", [.command, .shift])
            d[.openFiles] = .init("o", [.command, .option])
            d[.clear] = .init("k", .command)
        case .vim:
            d[.paneLeft] = .init("h", [.command, .option])
            d[.paneDown] = .init("j", [.command, .option])
            d[.paneUp] = .init("k", [.command, .option])
            d[.paneRight] = .init("l", [.command, .option])
        }
        return d
    }
    public subscript(_ c: AppCommand) -> KeyCombo? {
        if let own = changes[c] { return own }
        return Self.defaults(preset)[c]
    }
    public func command(for combo: KeyCombo) -> AppCommand? { AppCommand.allCases.first { self[$0] == combo } }
    /// Gives a shortcut to a command and takes it from the one that had it, which is returned.
    @discardableResult
    public mutating func set(_ combo: KeyCombo?, for command: AppCommand) -> AppCommand? {
        let other = combo.flatMap { self.command(for: $0) }.flatMap { $0 == command ? nil : $0 }
        if let other { changes[other] = .some(nil) }
        if combo == Self.defaults(preset)[command] { changes[command] = nil } else { changes[command] = .some(combo) }
        return other
    }
}
