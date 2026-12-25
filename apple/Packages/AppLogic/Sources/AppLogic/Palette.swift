import Foundation

@MainActor
public struct PaletteItem: Identifiable {
    public enum Group: Int, Sendable {
        case connect, tab, recent, host, workspace, snippet, action
        public var title: String {
            switch self {
            case .connect: "Connect"
            case .tab: "Open Tabs"
            case .recent: "Recent Hosts"
            case .host: "Hosts"
            case .workspace: "Workspaces"
            case .snippet: "Snippets"
            case .action: "Actions"
            }
        }
    }
    public nonisolated let id: String
    public let group: Group
    public let title: String
    public let detail: String
    public let symbol: String
    public let shortcut: String?
    public let run: @MainActor (WindowModel) -> Void
}

extension WindowModel {
    /// Everything that can be reached by typing a few letters. Without a query: tabs and all hosts, those used last first.
    public func palette(_ query: String) -> [PaletteItem] {
        let q = query.trimmingCharacters(in: .whitespaces)
        let lib = app.library
        var found: [(PaletteItem, Double)] = []
        func add(_ item: PaletteItem, _ texts: [String], bonus: Double = 0) {
            if q.isEmpty { return found.append((item, 0)) }
            if let s = texts.enumerated().compactMap({ i, t in Fuzzy.score(q, t).map { $0 - Double(i) * 3 } }).max() { found.append((item, s + bonus)) }
        }
        for t in tabs where t.id != selected || q.isEmpty {
            let id = t.id
            add(.init(id: "tab-\(id)", group: .tab, title: t.title, detail: "", symbol: t.symbol, shortcut: nil) { $0.select(id) }, [t.title], bonus: 3)
        }
        let recent = Dictionary(lib.recent.enumerated().map { ($1.hostId, $0) }) { a, _ in a }
        let latest = q.isEmpty ? lib.recent.prefix(5).compactMap { lib.host($0.hostId) } : []
        let others = lib.hosts.filter { h in !latest.contains { $0.id == h.id } }
        for h in latest + (q.isEmpty ? others.sorted { $0.value.title.localizedStandardCompare($1.value.title) == .orderedAscending } : others) {
            let id = h.id
            let group = lib.path(to: h.value.groupId).map(\.value.label).joined(separator: " / ")
            let detail = [h.value.label.isEmpty ? "" : h.value.address, group].filter { !$0.isEmpty }.joined(separator: " · ")
            add(
                .init(id: "host-\(id)", group: latest.contains { $0.id == id } ? .recent : .host, title: h.value.title, detail: detail, symbol: "server.rack", shortcut: nil) { $0.openHost(id) },
                [h.value.title, h.value.address] + h.value.tags + [group], bonus: recent[id].map { max(0, 4 - Double($0) * 0.4) } ?? 0)
        }
        if !q.isEmpty {
            for w in lib.workspaces {
                add(.init(id: "workspace-\(w.id)", group: .workspace, title: w.value.label, detail: "\(w.value.panes.count) terminals", symbol: "rectangle.split.2x2", shortcut: nil) { $0.open(w.value, id: w.id) }, [w.value.label])
            }
            if session != nil {
                for s in lib.snippets {
                    add(.init(id: "snippet-\(s.id)", group: .snippet, title: s.value.label, detail: s.value.script.replacingOccurrences(of: "\n", with: " ⏎ "), symbol: "curlybraces", shortcut: nil) { $0.app.start(snippet: s, in: $0) }, [s.value.label, s.value.script])
                }
            }
        }
        if !q.isEmpty {
            for s in Section.allCases where !app.preferences.hiddenSections.contains(s.rawValue) {
                add(.init(id: "section-\(s.rawValue)", group: .action, title: s.title, detail: "Open", symbol: s.symbol, shortcut: nil) { $0.section = s; $0.select(nil) }, [s.title], bonus: -1)
            }
            for h in lib.hosts {
                let id = h.id
                add(.init(id: "dashboard-\(id)", group: .action, title: "Dashboard of \(h.value.title)", detail: "", symbol: Section.dashboard.symbol, shortcut: nil) { $0.showDashboard(id) }, ["dashboard \(h.value.title)"], bonus: -4)
            }
        }
        for c in AppCommand.allCases where c != .palette && c.tabIndex == nil && (session != nil || !c.needsTerminal) && app.isAvailable(c) && !q.isEmpty {
            add(.init(id: "action-\(c.rawValue)", group: .action, title: c.title, detail: "", symbol: "command", shortcut: app.preferences.shortcuts[c]?.display) { $0.perform(c) }, [c.title], bonus: -2)
        }
        var out = q.isEmpty ? found.map(\.0) : found.sorted { ($0.1, $1.0.title) > ($1.1, $0.0.title) }.map(\.0)
        // Something that looks like an address can be connected to without saving it first.
        if let t = QuickTarget(q), t.address.contains(where: { ".:".contains($0) }) || t.user != nil || q.contains(" ") || out.isEmpty, lib.savedHost(matching: t) == nil {
            let to = (t.user.map { $0 + "@" } ?? "") + t.address + (t.port.map { ":\($0)" } ?? "")
            let name = switch t.protocol {
            case .telnet: "Telnet"
            case .mosh: "Mosh"
            default: "SSH"
            }
            out.insert(.init(id: "connect", group: .connect, title: "Connect to \(to)", detail: name, symbol: "bolt.horizontal", shortcut: nil) { $0.connect(t) }, at: 0)
        }
        return q.isEmpty ? out : Array(out.prefix(60))
    }
    /// Saves the host, so that its key and settings are remembered, and connects.
    public func connect(_ t: QuickTarget, vault: String = "personal") {
        if let known = app.library.savedHost(matching: t) { openHost(known.id); return }
        app.attempt {
            let id = try app.core.saveHost(vaultId: vault, id: nil, value: t.host)
            app.library.refresh([.host])
            openHost(id)
        }
    }

    public func perform(_ c: AppCommand) {
        if let i = c.tabIndex { if tabs.indices.contains(i) { select(tabs[i].id) }; return }
        func step(_ by: Int) {
            guard !tabs.isEmpty else { return }
            let i = tabs.firstIndex { $0.id == selected } ?? (by > 0 ? -1 : 0)
            select(tabs[(i + by + tabs.count) % tabs.count].id)
        }
        let t = terminalTab
        switch c {
        case .palette, .newTab: showsPalette.toggle()
        case .newLocalTerminal: if app.hasLocalTerminal { open(.local) }
        case .closePane: if let s = session { closePane(s.id) } else if let selected { closeTab(selected) }
        case .closeTab: if let selected { closeTab(selected) }
        case .reopenTab: reopen()
        case .nextTab: step(1)
        case .previousTab: step(-1)
        case .lastTab: if let last = tabs.last { select(last.id) }
        case .splitRight: split(.horizontal)
        case .splitDown: split(.vertical)
        case .nextPane: t?.focusNext(1); moved()
        case .previousPane: t?.focusNext(-1); moved()
        case .paneLeft: t?.focus(.left); moved()
        case .paneRight: t?.focus(.right); moved()
        case .paneUp: t?.focus(.up); moved()
        case .paneDown: t?.focus(.down); moved()
        case .focusMode: if let t, t.sessions.count > 1 { t.focusMode.toggle(); moved() }
        case .broadcast: if let t, t.sessions.count > 1 { t.broadcast.toggle() }
        case .saveWorkspace: if t != nil { asksWorkspaceName = true }
        case .find: if session != nil || tab?.log != nil { showsFind.toggle() }
        case .biggerText: zoom(1)
        case .smallerText: zoom(-1)
        case .normalText: session?.zoom = 0
        case .snippets: panel = panel == .snippets ? nil : .snippets
        case .history: panel = panel == .history ? nil : .history
        case .sidePanel: panel = panel == nil ? .snippets : nil
        case .suggestCommand, .explainOutput:
            guard session != nil else { return }
            showsAssistant = !showsAssistant || assistantExplains != (c == .explainOutput)
            assistantExplains = c == .explainOutput
        case .typePassword: if session?.typePassword() == false { app.report("No password is saved for this host.") }
        case .uploadFile: if session?.hostId != nil { showsUpload = true }
        case .openFiles: openFiles(host: session?.hostId)
        case .record: session?.toggleRecording()
        case .share: if let s = session, !s.isWatched { showsShare = true }
        case .reconnect: session?.reconnect()
        case .settings: showsSettings = true
        case .lock: app.lock.lock()
        // These need the text on the screen; the view does them.
        case .findNext, .findPrevious, .clear, .selectOutput, .previousPrompt, .nextPrompt:
            if let s = session { app.onTerminalCommand?(c, s, self) }
        case .tab1, .tab2, .tab3, .tab4, .tab5, .tab6, .tab7, .tab8: break
        }
    }
    private func moved() {
        app.updateVisibility()
        focusTerminal()
    }
    private func zoom(_ by: Double) {
        guard let s = session else { return }
        s.zoom = min(max(s.zoom + by, 6 - app.preferences.fontSize), 40)
    }
}
