import Foundation
import Observation

public let personal = "personal"

public struct TerminalLook: Equatable {
    public var theme: ThemeColors
    public var fontName: String
    public var fontSize: Double
    public var cursor: CursorStyle
    public init(theme: ThemeColors, fontName: String, fontSize: Double, cursor: CursorStyle) {
        (self.theme, self.fontName, self.fontSize, self.cursor) = (theme, fontName, fontSize, cursor)
    }
}

@MainActor @Observable
public final class AppModel {
    public struct Setup {
        public var databasePath: String
        /// 32 random bytes from the Keychain.
        public var databaseKey: Data
        public var services: PlatformServices
        public var keys: DeviceKeys
        public var cloud: CloudSync?
        /// `nil` hides everything that needs the account server.
        public var server: URL?
        public var hasLocalTerminal: Bool
        public var localStart: URL
        /// The hub for servers with this processor, packed with gzip.
        public var hubProgram: (_ processor: String) -> Data? = { _ in nil }
        public init(databasePath: String, databaseKey: Data, services: PlatformServices, keys: DeviceKeys, cloud: CloudSync?, server: URL?, hasLocalTerminal: Bool, localStart: URL) {
            (self.databasePath, self.databaseKey, self.services, self.keys) = (databasePath, databaseKey, services, keys)
            (self.cloud, self.server, self.hasLocalTerminal, self.localStart) = (cloud, server, hasLocalTerminal, localStart)
        }
    }

    @ObservationIgnored public let core: Core
    @ObservationIgnored public let services: PlatformServices
    public let library: Library
    public let prompts = PromptCenter()
    public let hasLocalTerminal: Bool
    public let localStart: URL
    @ObservationIgnored var hubProgram: (String) -> Data?
    public private(set) var tunnels: Tunnels!
    public private(set) var transfers: TransferQueue!
    public private(set) var sync: SyncCenter!
    public private(set) var account: AccountCenter!
    public private(set) var lock: AppLock!
    public private(set) var hubs: MonitorHubs!
    /// The hub that is on the screen.
    public var monitors: Monitors! { hubs.current }
    public private(set) var machines: Machines!
    @ObservationIgnored var servers: [String: ServerWatch] = [:]
    public private(set) var windows: [WindowModel] = []
    /// Messages for the user, newest last.
    public private(set) var messages: [(id: UUID, text: String)] = []
    public private(set) var builtin = builtinThemes()
    public var isDark = true
    @ObservationIgnored public var onTerminalCommand: ((AppCommand, Session, WindowModel) -> Void)?
    @ObservationIgnored public var onSessionsChanged: (() -> Void)?
    /// Something in a vault changed, here or on another device.
    @ObservationIgnored public var onDataChanged: (() -> Void)?
    @ObservationIgnored public var onSessionClosed: ((UUID) -> Void)?
    @ObservationIgnored private let bridge: PlatformBridge
    @ObservationIgnored private(set) var isActive = true

    public var preferences: Preferences {
        didSet {
            guard preferences != oldValue, !loadingPreferences else { return }
            attempt { try preferences.save(core, since: oldValue) }
            applyPreferences()
        }
    }
    @ObservationIgnored private var loadingPreferences = false
    public private(set) var invalidRules: [String] = []

    public init(_ s: Setup) throws {
        bridge = PlatformBridge(keys: s.keys)
        core = try Core.open(path: s.databasePath, key: s.databaseKey, platform: bridge)
        (services, hasLocalTerminal, localStart) = (s.services, s.hasLocalTerminal, s.localStart)
        hubProgram = s.hubProgram
        library = Library(core: core)
        preferences = Preferences.load(core)
        tunnels = Tunnels(app: self)
        transfers = TransferQueue(app: self)
        account = AccountCenter(app: self, server: s.server)
        sync = SyncCenter(app: self, cloud: s.cloud)
        lock = AppLock(app: self)
        hubs = MonitorHubs(app: self)
        machines = Machines(app: self)
        bridge.onChange { [weak self] in self?.dataChanged($0) }
        applyPreferences()
        lock.started()
    }
    /// After the first window is there.
    public func start() {
        account.start()
        sync.start()
        hubs.start()
        tunnels.startAutomatic()
    }

    private func applyPreferences() {
        invalidRules = core.setHighlightRules(rules: preferences.highlight ? preferences.highlightRules : [])
        try? core.setLocalPreference(name: "history", value: preferences.keepHistory ? "on" : "off")
    }
    private func dataChanged(_ kinds: Set<ItemKind>) {
        let rules = library.rules
        library.refresh(kinds)
        if kinds.contains(.portRule) { tunnels.rulesChanged(rules) }
        if kinds.contains(.setting) {
            let new = Preferences.load(core)
            if new != preferences {
                loadingPreferences = true
                preferences = new
                loadingPreferences = false
                applyPreferences()
            }
        }
        sync.changed()
        onDataChanged?()
    }
    public func change(_ kinds: Set<ItemKind>, _ f: () throws -> Void) {
        attempt {
            try f()
            library.refresh(kinds)
        }
    }
    func reloadedVault(_ id: String) -> Vault? {
        library.refresh([])
        return library.vault(id)
    }

    public func report(_ text: String) {
        guard !text.isEmpty, messages.last?.text != text else { return }
        messages.append((id: UUID(), text: text))
        messages = messages.suffix(5)
    }
    public func report(_ e: Error) { if let t = e.userText { report(t) } }
    public func dismiss(_ id: UUID) { messages.removeAll { $0.id == id } }
    @discardableResult
    public func attempt<T>(_ f: () throws -> T) -> T? {
        do { return try f() } catch { report(error); return nil }
    }
    public func attempt(_ f: @escaping @MainActor () async throws -> Void) { Task { do { try await f() } catch { report(error) } } }

    func notify(_ s: Session, title: String, body: String) {
        guard !isActive || !s.isVisible else { return }
        services.notify(title: title, body: body, sessionId: s.id)
    }

    public func makeWindow() -> WindowModel {
        let w = WindowModel(app: self)
        windows.append(w)
        return w
    }
    /// Its tabs move to another window if there is one; closing a window should not end work.
    public func close(_ w: WindowModel, endingSessions: Bool = false) {
        if !endingSessions, let other = windows.first(where: { $0 !== w }) { w.tabs.forEach { other.take($0.id) } } else { w.closeAll() }
        windows.removeAll { $0 === w }
    }
    public var sessions: [Session] { windows.flatMap { $0.tabs.compactMap(\.terminal).flatMap(\.ordered) } }
    public func session(_ id: UUID) -> Session? { sessions.first { $0.id == id } }
    @discardableResult
    public func show(_ id: UUID) -> WindowModel? {
        for w in windows {
            for t in w.tabs {
                if t.terminal?.sessions[id] != nil {
                    t.terminal?.active = id
                    w.select(t.id)
                    return w
                }
            }
        }
        return nil
    }
    public func isAvailable(_ c: AppCommand) -> Bool {
        switch c {
        case .newLocalTerminal: hasLocalTerminal
        case .share: account.isConfigured
        case .suggestCommand, .explainOutput: hasAssistant
        default: true
        }
    }

    func makeSession(_ source: SessionSource, start: Session.Start = .init(), name: String? = nil) -> Session {
        let title: String = switch source {
        case .host(let id): library.host(id)?.value.title ?? "Unknown host"
        case .local: ""
        case .watched: "Shared terminal"
        }
        return Session(app: self, source: source, name: name ?? title, start: start)
    }
    func updateVisibility() {
        for w in windows {
            for t in w.tabs {
                guard let t = t.terminal else { continue }
                for s in t.ordered { s.setVisible(isActive && t.id == w.selected && (!t.focusMode || s.id == t.active)) }
            }
        }
    }
    func sessionChanged(_ s: Session) {
        if s.state == .connected { library.refreshRecent() }
        saveTabs()
        onSessionsChanged?()
    }
    func typed(_ d: Data, in s: Session) {
        s.send(d)
        guard let t = windows.lazy.flatMap(\.tabs).compactMap(\.terminal).first(where: { $0.sessions[s.id] != nil }), t.broadcast, !t.excluded.contains(s.id) else { return }
        for other in t.ordered where other !== s && !t.excluded.contains(other.id) && !other.isWatched { other.send(d) }
    }

    public func becameActive() {
        isActive = true
        lock.returned()
        sessions.forEach { $0.wake() }
        tunnels.wake()
        sync.start()
        sync.returned()
        hubs.start()
        updateVisibility()
    }
    public func resignedActive() {
        isActive = false
        lock.left()
        updateVisibility()
        saveTabs()
    }
    /// The system is about to stop the app (iPad).
    public func enteredBackground() {
        sync.pause()
        hubs.pause()
    }

    private struct StoredPane: Codable { var host: String?; var name: String; var directory: String?; var startup: String?; var command: String? }
    private struct StoredTab: Codable { var name: String; var layout: String; var panes: [StoredPane]; var broadcast: Bool; var focus: Bool; var workspace: String?; var pinned: Bool; var color: String? }

    func saveTabs() {
        guard restored else { return }
        let all = windows.flatMap(\.tabs).compactMap { t -> StoredTab? in
            guard let t = t.terminal else { return nil }
            let w = t.saved
            guard !w.panes.isEmpty else { return nil }
            let panes = t.ordered.filter { !$0.isWatched }.map { StoredPane(host: $0.hostId, name: $0.name, directory: $0.directory, startup: $0.start.startup, command: $0.start.command) }
            return StoredTab(name: t.name, layout: w.layout, panes: panes, broadcast: t.broadcast, focus: t.focusMode, workspace: t.workspaceId, pinned: t.pinned, color: t.color)
        }
        if let d = try? JSONEncoder().encode(all) { try? core.setLocalPreference(name: "tabs", value: String(decoding: d, as: UTF8.self)) }
    }
    @ObservationIgnored private var restored = false
    public func restoreTabs(in w: WindowModel) {
        guard !restored else { return }
        defer { restored = true }
        guard preferences.restoreTabs, let text = try? core.localPreference(name: "tabs"), let tabs = try? JSONDecoder().decode([StoredTab].self, from: Data(text.utf8)) else { return }
        for t in tabs {
            let panes = t.panes.filter { $0.host.map { library.host($0) != nil } ?? hasLocalTerminal }
            guard !panes.isEmpty else { continue }
            var saved = blankWorkspace()
            saved.label = t.name
            saved.layout = panes.count == t.panes.count ? t.layout : ""
            saved.panes = panes.map { WorkspacePane(hostId: $0.host, title: $0.name, workingDirectory: $0.directory, command: $0.startup) }
            (saved.broadcast, saved.focusMode) = (t.broadcast, t.focus)
            w.open(saved, id: t.workspace)
            w.terminalTab?.pinned = t.pinned
            w.terminalTab?.color = t.color
        }
        if let first = w.tabs.first { w.select(first.id) }
    }

    /// Red comes last: it looks like something went wrong.
    private static let paints = ["Blue", "Green", "Orange", "Purple", "Cyan", "Yellow", "Red"].compactMap { n in colorChoices.first { $0.0 == n }?.1 }
    func paint(_ s: Session) {
        guard s.color == nil else { return }
        let used = windows.flatMap(\.tabs).compactMap(\.terminal).flatMap { t in t.ordered.compactMap { t.color ?? ownColor($0) ?? $0.color } }
        s.color = Self.paints.min { a, b in used.count { $0 == a } < used.count { $0 == b } }
    }
    private func ownColor(_ s: Session) -> String? { s.hostId.flatMap { library.host($0) }.flatMap { try? core.effectiveSettings(host: $0.value).settings.colorTag } }
    public func color(of s: Session) -> String? { preferences.colorTabs ? ownColor(s) ?? s.color : nil }
    public func color(of t: TerminalTab) -> String? { t.color ?? t.ordered.first.flatMap(color(of:)) }

    public var themes: [ThemeColors] { builtin + library.themes.map { .init($0.value) } }
    /// By name for built-in themes, by id for the user's own.
    public func theme(_ id: String?) -> ThemeColors? {
        guard let id, !id.isEmpty else { return nil }
        return library.themes.first { $0.id == id }.map { .init($0.value) } ?? builtin.first { $0.name == id }
    }
    public var defaultTheme: ThemeColors {
        let light = preferences.themeFollowsSystem && !isDark
        return theme(light ? preferences.lightTheme : preferences.darkTheme) ?? builtin.first { $0.isDark != light } ?? builtin[0]
    }
    public func look(_ s: Session) -> TerminalLook {
        let own = s.hostId.flatMap { library.host($0) }.flatMap { try? core.effectiveSettings(host: $0.value).settings }
        return TerminalLook(
            theme: theme(s.themeId) ?? theme(own?.themeId) ?? defaultTheme, fontName: own?.fontName ?? preferences.fontName,
            fontSize: max(5, (own?.fontSize ?? preferences.fontSize) + s.zoom), cursor: own?.cursorStyle ?? preferences.cursor)
    }

    // The name is from when only Claude was possible; another one would lose saved keys.
    private static let assistantKey = "claude-api-key"
    public var guestName: String {
        get { (try? core.localPreference(name: "guest-name")).flatMap { $0.isEmpty ? nil : $0 } ?? services.deviceName }
        set { attempt { try core.setLocalPreference(name: "guest-name", value: newValue) } }
    }
    public private(set) var assistantChanged = 0
    public var hasAssistant: Bool {
        _ = assistantChanged
        return services.readSecret(Self.assistantKey, shared: true) != nil
    }
    public var assistantTitle: String? { hasAssistant ? (try? assistant()).flatMap { assistantName(apiKey: $0) } : nil }
    public func setAssistantKey(_ k: String?) {
        let clean = k?.trimmingCharacters(in: .whitespacesAndNewlines)
        services.writeSecret(Self.assistantKey, clean.flatMap { $0.isEmpty ? nil : Data($0.utf8) }, shared: true)
        assistantChanged += 1
    }
    private func assistant() throws -> String {
        guard let k = services.readSecret(Self.assistantKey, shared: true) else { throw CoreError.Failed(message: "Add your Anthropic or OpenAI API key in Settings first") }
        return String(decoding: k, as: UTF8.self)
    }
    /// The screen's text is only sent along when the user asks about it.
    private func context(_ s: Session?, output: Bool) -> AssistContext {
        .init(os: s?.hostId.flatMap { library.host($0)?.value.icon }, shell: nil, directory: s?.directory, output: output ? s?.surface?.visibleText : nil)
    }
    public func suggestCommand(_ request: String, for s: Session?) async throws -> CommandSuggestion {
        try await core.suggestCommand(apiKey: assistant(), request: request, context: context(s, output: false))
    }
    public func explainOutput(_ question: String, for s: Session, text: String?) async throws -> String {
        var c = context(s, output: true)
        if let text, !text.isEmpty { c.output = text }
        return try await core.explainOutput(apiKey: assistant(), question: question, context: c)
    }
}
extension ThemeColors {
    public init(_ t: TerminalTheme) { self.init(name: t.name, isDark: t.isDark, foreground: t.foreground, background: t.background, cursor: t.cursor, selection: t.selection, ansi: t.ansi) }
}
extension TerminalTheme {
    public init(_ t: ThemeColors) { self.init(name: t.name, isDark: t.isDark, foreground: t.foreground, background: t.background, cursor: t.cursor, selection: t.selection, ansi: t.ansi) }
}
