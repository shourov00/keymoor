import CoreKit
import Foundation

public enum Appearance: String, Codable, CaseIterable, Sendable { case system, light, dark }
public enum TabPlacement: String, Codable, CaseIterable, Sendable { case top, side }
public enum BellChoice: String, Codable, CaseIterable, Sendable { case none, sound, flash, both }
public enum HostLayout: String, Codable, CaseIterable, Sendable { case grid, list }
public enum HostSort: String, Codable, CaseIterable, Sendable { case custom, name, recent }
public enum SwipeAction: String, Codable, CaseIterable, Sendable { case none, arrows, switchTab }
public enum DoubleTapAction: String, Codable, CaseIterable, Sendable { case selectWord, tab }

/// Settings that follow the user to their other devices. Fields missing in stored data (written by
/// an older version) keep their defaults.
public struct Preferences: Equatable, Sendable {
    public var appearance = Appearance.system
    /// `#RRGGBB`, or empty for the colour of the design.
    public var accent = ""
    public var tabs = TabPlacement.top
    public var colorTabs = true
    public var hostLayout = HostLayout.grid
    public var hostSort = HostSort.custom
    public var showTags = true
    public var compact = false
    public var hiddenSections: [String] = []
    public var lightTheme = ""
    public var darkTheme = ""
    public var themeFollowsSystem = false
    public var fontName = ""
    public var fontSize = 13.0
    public var lineLimit = 10_000
    public var cursor = CursorStyle.block
    public var cursorBlinks = true
    public var opacity = 1.0
    public var minimumContrast = 1.0
    public var brightBold = true
    public var bell = BellChoice.sound
    public var bellNotifies = true
    public var padding = 6.0
    public var highlight = true
    public var highlightRules: [HighlightRule] = defaultHighlightRules()
    public var suggestions = true
    public var suggestWhileTyping = true
    public var optionIsMeta = true
    public var backspaceSendsH = false
    public var copyOnSelect = false
    public var rightClickPastes = false
    public var confirmMultilinePaste = true
    /// Programs on the server may put text on the clipboard (OSC 52). Reading it is never allowed.
    public var remoteClipboard = true
    public var bar: [BarGroup] = BarGroup.standard
    public var swipe = SwipeAction.arrows
    public var doubleTap = DoubleTapAction.selectWord
    public var holdForArrows = true
    public var shortcuts = Shortcuts()
    public var confirmClose = true
    public var restoreTabs = true
    public var keepHistory = true
    public var notifyWhenDone = true
    public var editorPrefersSystem = false
    public var showHiddenFiles = false
    public var parallelTransfers = 3
    /// The user's Wazuh server as their servers reach it, and where its dashboard is.
    public var wazuhServer = ""
    public var wazuhDashboard = ""
    public init() {}
}

extension HighlightRule: @retroactive Codable {
    enum Keys: String, CodingKey { case name, pattern, color, ignoreCase, enabled }
    public init(from d: Decoder) throws {
        let c = try d.container(keyedBy: Keys.self)
        try self.init(
            name: c.decode(String.self, forKey: .name), pattern: c.decode(String.self, forKey: .pattern), color: c.decode(String.self, forKey: .color),
            ignoreCase: c.decode(Bool.self, forKey: .ignoreCase), enabled: c.decode(Bool.self, forKey: .enabled))
    }
    public func encode(to e: Encoder) throws {
        var c = e.container(keyedBy: Keys.self)
        try c.encode(name, forKey: .name)
        try c.encode(pattern, forKey: .pattern)
        try c.encode(color, forKey: .color)
        try c.encode(ignoreCase, forKey: .ignoreCase)
        try c.encode(enabled, forKey: .enabled)
    }
}
extension CursorStyle: @retroactive Codable {
    public init(from d: Decoder) throws {
        switch try d.singleValueContainer().decode(String.self) {
        case "bar": self = .bar
        case "underline": self = .underline
        default: self = .block
        }
    }
    public func encode(to e: Encoder) throws {
        var c = e.singleValueContainer()
        try c.encode(self == .bar ? "bar" : self == .underline ? "underline" : "block")
    }
}

/// One entry per setting, stored as separate items so that changes on two devices do not overwrite
/// each other.
@MainActor
struct PreferenceField {
    let name: String
    let write: (Preferences) -> String?
    let read: (inout Preferences, String) -> Void
    let same: (Preferences, Preferences) -> Bool

    init<T: Codable & Equatable>(_ name: String, _ path: WritableKeyPath<Preferences, T>) {
        self.name = name
        // Wrapped in a list: JSON fragments are not accepted everywhere.
        write = { p in (try? JSONEncoder().encode([p[keyPath: path]])).map { String(decoding: $0, as: UTF8.self) } }
        read = { p, text in
            if let v = try? JSONDecoder().decode([T].self, from: Data(text.utf8)).first { p[keyPath: path] = v }
        }
        same = { $0[keyPath: path] == $1[keyPath: path] }
    }

    static let all: [PreferenceField] = [
        .init("appearance", \.appearance), .init("accent", \.accent), .init("tabs", \.tabs), .init("colorTabs", \.colorTabs), .init("hostLayout", \.hostLayout), .init("hostSort", \.hostSort),
        .init("showTags", \.showTags), .init("compact", \.compact), .init("hiddenSections", \.hiddenSections), .init("lightTheme", \.lightTheme),
        .init("darkTheme", \.darkTheme), .init("themeFollowsSystem", \.themeFollowsSystem), .init("fontName", \.fontName), .init("fontSize", \.fontSize),
        .init("lineLimit", \.lineLimit), .init("cursor", \.cursor), .init("cursorBlinks", \.cursorBlinks), .init("opacity", \.opacity),
        .init("minimumContrast", \.minimumContrast), .init("brightBold", \.brightBold), .init("bell", \.bell),
        .init("bellNotifies", \.bellNotifies), .init("padding", \.padding), .init("highlight", \.highlight), .init("highlightRules", \.highlightRules),
        .init("suggestions", \.suggestions), .init("suggestWhileTyping", \.suggestWhileTyping), .init("optionIsMeta", \.optionIsMeta),
        .init("backspaceSendsH", \.backspaceSendsH), .init("copyOnSelect", \.copyOnSelect), .init("rightClickPastes", \.rightClickPastes),
        .init("confirmMultilinePaste", \.confirmMultilinePaste), .init("remoteClipboard", \.remoteClipboard), .init("bar", \.bar), .init("swipe", \.swipe),
        .init("doubleTap", \.doubleTap), .init("holdForArrows", \.holdForArrows),
        .init("shortcuts", \.shortcuts), .init("confirmClose", \.confirmClose), .init("restoreTabs", \.restoreTabs), .init("keepHistory", \.keepHistory),
        .init("notifyWhenDone", \.notifyWhenDone), .init("editorPrefersSystem", \.editorPrefersSystem), .init("showHiddenFiles", \.showHiddenFiles),
        .init("parallelTransfers", \.parallelTransfers), .init("wazuhServer", \.wazuhServer), .init("wazuhDashboard", \.wazuhDashboard),
    ]
}
extension Preferences {
    @MainActor static func load(_ core: Core) -> Preferences {
        var p = Preferences()
        for f in PreferenceField.all {
            if let text = try? core.preference(name: f.name) { f.read(&p, text) }
        }
        return p
    }
    @MainActor func save(_ core: Core, since old: Preferences) throws {
        for f in PreferenceField.all where !f.same(self, old) {
            if let text = f.write(self) { try core.setPreference(name: f.name, value: text) }
        }
    }
}
