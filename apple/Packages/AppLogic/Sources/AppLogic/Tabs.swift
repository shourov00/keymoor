import CoreKit
import Foundation
import Observation

/// The same as in the web version, so that a colour chosen there is one of these here.
public let colorChoices = [("Red", "#EF7681"), ("Orange", "#EE9A5A"), ("Yellow", "#E3BE4F"), ("Green", "#5DC98F"), ("Cyan", "#4FC3DC"), ("Blue", "#6FB2EE"), ("Purple", "#B594EA"), ("Grey", "#94A5AD")]

@MainActor @Observable
public final class TerminalTab: Identifiable {
    public static let maximum = 16
    public nonisolated let id = UUID()
    public internal(set) var tree: PaneTree<UUID>
    public internal(set) var sessions: [UUID: Session]
    public var active: UUID
    public var focusMode = false
    /// What is typed goes to every pane, except those taken out.
    public var broadcast = false
    public var excluded = Set<UUID>()
    public var name = ""
    public var workspaceId: String?
    public var pinned = false
    public var color: String?

    init(_ s: Session) {
        tree = .leaf(s.id)
        sessions = [s.id: s]
        active = s.id
    }
    public var session: Session { sessions[active]! }
    public var ordered: [Session] { tree.leaves.compactMap { sessions[$0] } }
    public var title: String {
        if !name.isEmpty { return name }
        let names = ordered.map(\.title)
        return names.count == 1 ? names[0] : Set(names).count == 1 ? "\(names[0]) ×\(names.count)" : session.title + " +\(names.count - 1)"
    }
    public var dot: SessionDot { ordered.map(\.dot).max() ?? .none }
    public var isFull: Bool { sessions.count >= Self.maximum }

    func add(_ s: Session, _ axis: PaneTree<UUID>.Axis, beside: UUID? = nil, before: Bool = false) {
        sessions[s.id] = s
        tree = tree.inserting(s.id, beside: beside ?? active, axis, before: before)
        active = s.id
    }
    /// Returns false if it was the last pane.
    func remove(_ id: UUID) -> Bool {
        let order = tree.leaves
        guard let rest = tree.removing(id) else { return false }
        tree = rest
        sessions[id] = nil
        excluded.remove(id)
        if active == id {
            let i = order.firstIndex(of: id) ?? 0
            active = rest.leaves[min(max(i - 1, 0), rest.leaves.count - 1)]
        }
        if sessions.count == 1 { (focusMode, broadcast) = (false, false) }
        return true
    }
    public func setRatio(_ r: Double, at path: [Bool]) { tree = tree.settingRatio(r, at: path) }
    public func balance() { tree = tree.balanced() }
    public func swap(_ a: UUID, _ b: UUID) { tree = tree.swapping(a, b) }
    public func focusNext(_ by: Int) {
        let l = tree.leaves
        guard let i = l.firstIndex(of: active) else { return }
        active = l[(i + by + l.count) % l.count]
    }
    public func focus(_ d: PaneTree<UUID>.Direction) { if let n = tree.neighbour(of: active, d) { active = n } }
}

@MainActor
public final class LogTab: Identifiable {
    public nonisolated let id = UUID()
    public let entry: SessionLogEntry
    init(_ e: SessionLogEntry) { entry = e }
}

public enum TabContent {
    case terminal(TerminalTab)
    case files(FilesTab)
    case log(LogTab)
}
public struct Tab: Identifiable {
    public let content: TabContent
    @MainActor public var id: UUID {
        switch content {
        case .terminal(let t): t.id
        case .files(let f): f.id
        case .log(let l): l.id
        }
    }
    @MainActor public var title: String {
        switch content {
        case .terminal(let t): t.title
        case .files(let f): f.title
        case .log(let l): l.entry.value.title
        }
    }
    public var terminal: TerminalTab? { if case .terminal(let t) = content { t } else { nil } }
    public var files: FilesTab? { if case .files(let f) = content { f } else { nil } }
    public var log: LogTab? { if case .log(let l) = content { l } else { nil } }
    public var symbol: String {
        switch content {
        case .terminal: "terminal"
        case .files: "folder"
        case .log: Section.logs.symbol
        }
    }
}

public enum SidePanel: String, CaseIterable, Sendable { case snippets, history, sharing, files }

public enum Section: String, CaseIterable, Sendable, Identifiable {
    case hosts, dashboard, monitor, machines, files, snippets, keys, forwarding, workspaces, knownHosts, logs
    public var id: String { rawValue }
    public var title: String {
        switch self {
        case .hosts: "Hosts"
        case .dashboard: "Dashboard"
        case .monitor: "Monitor"
        case .machines: "Machines"
        case .files: "SFTP"
        case .keys: "Keys & Identities"
        case .forwarding: "Port Forwarding"
        case .snippets: "Snippets"
        case .workspaces: "Workspaces"
        case .knownHosts: "Known Hosts"
        case .logs: "Logs"
        }
    }
    public var symbol: String {
        switch self {
        case .hosts: "server.rack"
        case .dashboard: "waveform.path.ecg"
        case .monitor: "bell.badge"
        case .machines: "macbook.and.iphone"
        case .files: "folder"
        case .keys: "key"
        case .forwarding: "arrow.left.arrow.right"
        case .snippets: "curlybraces"
        case .workspaces: "rectangle.split.2x2"
        case .knownHosts: "checkmark.shield"
        case .logs: "text.book.closed"
        }
    }
}

@MainActor @Observable
public final class WindowModel: Identifiable {
    public nonisolated let id = UUID()
    @ObservationIgnored public unowned let app: AppModel
    public private(set) var tabs: [Tab] = []
    /// `nil` shows the home screen.
    public private(set) var selected: UUID?
    public var section = Section.hosts
    public var dashboardHost: String?
    @ObservationIgnored private var keptFiles: FilesTab?
    public var dashboardPage = DashboardPage.overview
    public var dashboardLog: LogSource?
    public var panel: SidePanel?
    public var showsPalette = false
    public var showsFind = false
    public var showsAssistant = false
    public var assistantExplains = false
    public var asksWorkspaceName = false
    public var showsShare = false
    public var showsUpload = false
    public var showsSettings = false
    public var snippetRequest: SnippetRequest?
    /// An address from a link of another app: the user is asked before anything is connected.
    public var linkTarget: QuickTarget?
    public var invitation: String?
    public var hostRun: HostRun?
    /// What closing would interrupt, while the user is asked.
    public var closing: UUID?
    private var closed: [(source: SessionSource, name: String, start: Session.Start)] = []

    init(app: AppModel) { self.app = app }

    public var tab: Tab? { tabs.first { $0.id == selected } }
    public var terminalTab: TerminalTab? { tab?.terminal }
    public var session: Session? { terminalTab?.session }

    @discardableResult
    public func open(_ source: SessionSource, start: Session.Start = .init(), name: String? = nil, select: Bool = true) -> Session {
        let s = app.makeSession(source, start: start, name: name)
        insert(.init(content: .terminal(TerminalTab(s))), select: select)
        s.open()
        return s
    }
    @discardableResult
    public func openHost(_ id: String) -> Session { open(.host(id)) }
    /// A whole group side by side, sixteen at a time.
    public func openHosts(_ ids: [String], name: String = "") {
        for i in stride(from: 0, to: ids.count, by: TerminalTab.maximum) {
            let sessions = ids[i..<min(i + TerminalTab.maximum, ids.count)].map { app.makeSession(.host($0)) }
            guard let t = tab(with: sessions, .grid(sessions.map(\.id))) else { continue }
            t.name = name
            insert(.init(content: .terminal(t)))
            sessions.forEach { $0.open() }
        }
    }
    private func tab(with sessions: [Session], _ tree: PaneTree<UUID>?) -> TerminalTab? {
        guard let first = sessions.first, let tree else { return nil }
        let t = TerminalTab(first)
        t.sessions = Dictionary(uniqueKeysWithValues: sessions.map { ($0.id, $0) })
        t.tree = tree
        return t
    }
    /// The two sides of the SFTP page, which stay as they were left.
    public func filesPage() -> FilesTab {
        if let keptFiles { return keptFiles }
        let t = FilesTab(app: app, host: nil)
        keptFiles = t
        return t
    }
    public func openFiles(host: String?) { insert(.init(content: .files(FilesTab(app: app, host: host)))) }
    public func openLog(_ e: SessionLogEntry) {
        if let t = tabs.first(where: { $0.log?.entry.id == e.id }) { return select(t.id) }
        insert(.init(content: .log(LogTab(e))))
    }
    private func insert(_ t: Tab, select: Bool = true) {
        let at = tabs.firstIndex { $0.id == selected }.map { $0 + 1 } ?? tabs.count
        tabs.insert(t, at: at)
        t.terminal?.ordered.forEach(app.paint)
        if select { self.select(t.id) }
    }

    public func select(_ id: UUID?) {
        selected = id
        (showsFind, showsPalette) = (false, false)
        app.updateVisibility()
        if id != nil { focusTerminal() }
    }
    public func focusTerminal() { session?.surface?.focus() }
    public func activate(_ session: UUID) {
        terminalTab?.active = session
        app.updateVisibility()
        focusTerminal()
    }
    public func moveTab(_ id: UUID, before other: UUID?) {
        guard id != other, let i = tabs.firstIndex(where: { $0.id == id }) else { return }
        let t = tabs.remove(at: i)
        tabs.insert(t, at: other.flatMap { o in tabs.firstIndex { $0.id == o } } ?? tabs.count)
    }
    public func merge(tab id: UUID, into target: UUID, beside pane: UUID, _ axis: PaneTree<UUID>.Axis, before: Bool) {
        guard id != target, let from = tabs.first(where: { $0.id == id })?.terminal, let to = tabs.first(where: { $0.id == target })?.terminal,
            from.sessions.count + to.sessions.count <= TerminalTab.maximum
        else { return }
        var beside = pane
        var first = true
        for s in from.ordered {
            to.add(s, axis, beside: beside, before: first && before)
            (beside, first) = (s.id, false)
        }
        tabs.removeAll { $0.id == id }
        select(target)
    }
    public func detach(_ session: UUID) {
        guard let t = tabs.first(where: { $0.terminal?.sessions[session] != nil })?.terminal, t.sessions.count > 1, let s = t.sessions[session] else { return }
        _ = t.remove(session)
        insert(.init(content: .terminal(TerminalTab(s))))
    }
    /// Another window takes a tab over, with its sessions running on.
    public func take(_ id: UUID) {
        guard let from = app.windows.first(where: { $0 !== self && $0.tabs.contains { $0.id == id } }), let t = from.tabs.first(where: { $0.id == id }) else { return }
        from.tabs.removeAll { $0.id == id }
        if from.selected == id { from.select(from.tabs.last?.id) }
        insert(t)
    }

    /// The new pane goes to the same host and folder.
    public func split(_ axis: PaneTree<UUID>.Axis, source: SessionSource? = nil) {
        guard let t = terminalTab, !t.isFull else { return }
        let old = t.session
        guard source != nil || !old.isWatched else { return }
        let s = app.makeSession(source ?? old.source, start: .init(directory: source == nil ? old.directory : nil), name: source == nil ? old.name : nil)
        t.add(s, axis)
        app.paint(s)
        app.updateVisibility()
        s.open()
        focusTerminal()
    }
    public func closePane(_ id: UUID, asking: Bool = true) {
        guard let t = tabs.first(where: { $0.terminal?.sessions[id] != nil })?.terminal, let s = t.sessions[id] else { return }
        if asking, app.preferences.confirmClose, s.state == .connected, s.running != nil || s.program?.state == .working {
            closing = id
            return
        }
        if t.sessions.count == 1 { return closeTab(t.id, asking: false) }
        remember(s)
        s.close()
        _ = t.remove(id)
        app.updateVisibility()
        focusTerminal()
    }
    public func closeTab(_ id: UUID, asking: Bool = true) {
        guard let i = tabs.firstIndex(where: { $0.id == id }) else { return }
        if let t = tabs[i].terminal {
            if asking, app.preferences.confirmClose, t.ordered.contains(where: { $0.state == .connected && $0.running != nil }) {
                closing = id
                return
            }
            t.ordered.forEach { remember($0); $0.close() }
        }
        tabs[i].files?.close()
        tabs.remove(at: i)
        if selected == id { select(tabs.isEmpty ? nil : tabs[min(i, tabs.count - 1)].id) }
        app.saveTabs()
    }
    public func closeAnyway() {
        guard let id = closing else { return }
        closing = nil
        if tabs.contains(where: { $0.id == id }) { closeTab(id, asking: false) } else { closePane(id, asking: false) }
    }
    public func closeOthers(_ id: UUID) { tabs.filter { $0.id != id && $0.terminal?.pinned != true }.forEach { closeTab($0.id) } }
    private func remember(_ s: Session) {
        guard !s.isWatched else { return }
        closed.append((source: s.source, name: s.name, start: .init(command: s.start.command, directory: s.directory)))
        closed = closed.suffix(20)
    }
    public func reopen() {
        guard let c = closed.popLast() else { return }
        open(c.source, start: c.start, name: c.name)
    }
    func closeAll() { tabs.forEach { closeTab($0.id, asking: false) } }

    public func saveWorkspace(name: String, vault: String = "personal") {
        guard let t = terminalTab else { return }
        t.name = name
        app.attempt { t.workspaceId = try app.core.saveWorkspace(vaultId: vault, id: t.workspaceId, value: t.saved) }
    }
    public func open(_ w: SavedWorkspace, id: String?) {
        let sessions = w.panes.prefix(TerminalTab.maximum).map { p in
            app.makeSession(p.hostId.map { .host($0) } ?? .local, start: .init(directory: p.workingDirectory, startup: p.command), name: p.title.isEmpty ? nil : p.title)
        }
        let tree = PaneTree<Int>(json: w.layout, count: sessions.count)?.map { sessions[$0].id } ?? .grid(sessions.map(\.id))
        guard let t = tab(with: sessions, tree) else { return }
        (t.name, t.workspaceId, t.broadcast, t.focusMode) = (w.label, id, w.broadcast, w.focusMode)
        insert(.init(content: .terminal(t)))
        sessions.forEach { $0.open() }
    }
}
extension TerminalTab {
    public var saved: SavedWorkspace {
        var w = blankWorkspace()
        let order = ordered.filter { !$0.isWatched }
        w.label = name
        w.panes = order.map { s in
            WorkspacePane(hostId: s.hostId, title: s.name, workingDirectory: s.directory ?? s.start.directory, command: s.start.startup)
        }
        let number = Dictionary(uniqueKeysWithValues: order.enumerated().map { ($1.id, $0) })
        var t: PaneTree<UUID>? = tree
        for s in ordered where s.isWatched { t = t?.removing(s.id) }
        w.layout = t?.map { number[$0] ?? 0 }.json ?? ""
        (w.broadcast, w.focusMode) = (broadcast, focusMode)
        return w
    }
}
