import AppLogic
import SwiftUI

struct Shell: View {
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        #if os(iOS)
        if size == .compact { NarrowShell() } else { WideShell() }
        #else
        WideShell()
        #endif
    }
}

private extension AppModel {
    var shownSections: [HomeSection] { HomeSection.allCases.filter { !preferences.hiddenSections.contains($0.rawValue) } }
}
extension WindowModel {
    func go(_ s: HomeSection) {
        section = s
        select(nil)
    }
}

private struct WideShell: View {
    @Environment(WindowModel.self) private var window
    @State private var columns = NavigationSplitViewVisibility.automatic
    var body: some View {
        NavigationSplitView(columnVisibility: $columns) { Sidebar() } detail: {
            // Two stacks, so that a page that was pushed never stays on top of a terminal.
            ZStack {
                if window.tab != nil { NavigationStack { OpenTab() }.sidePanel(window) } else { NavigationStack { HomeView(section: window.section) }.id(window.section) }
            }
            #if os(macOS)
            .toolbar {
                ToolbarItem(placement: .navigation) {
                    Button("Show or Hide Sidebar", systemImage: "sidebar.left") { withAnimation { columns = columns == .detailOnly ? .all : .detailOnly } }.buttonStyle(.borderless).help("Show or hide the sidebar")
                }
                .sharedBackgroundVisibility(.hidden)
            }
            #endif
        }
    }
}

/// Not the system's list: that one fills the chosen row with the accent, and lets the desktop shine through.
private struct Sidebar: View {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    private let parts: [(name: String, sections: [HomeSection])] = [("", [.hosts, .files, .dashboard, .monitor, .machines]), ("Library", [.keys, .snippets, .forwarding, .workspaces]), ("Records", [.knownHosts, .logs])]
    var body: some View {
        let shown = app.shownSections
        ScrollView {
            VStack(alignment: .leading, spacing: 3) {
                search.padding(.bottom, 12)
                ForEach(parts, id: \.name) { part in
                    let list = part.sections.filter(shown.contains)
                    if !list.isEmpty, !part.name.isEmpty { heading(part.name) }
                    ForEach(list) { s in
                        SideRow(isOn: window.selected == nil && window.section == s) { window.go(s) } content: {
                            SideLabel(title: s.title, symbol: s.symbol)
                            if s == .monitor, app.monitors.down > 0 { Chip("\(app.monitors.down)", tone: .bad) }
                        }
                        .accessibilityIdentifier("section-\(s.rawValue)")
                    }
                }
                if app.preferences.tabs == .side, !window.tabs.isEmpty {
                    heading("Open")
                    ForEach(window.tabs) { t in SideRow(isOn: window.selected == t.id) { window.select(t.id) } content: { TabRow(tab: t) } }
                }
            }
            .padding(.horizontal, 12).padding(.top, 6).padding(.bottom, 12)
        }
        .scrollBounceBehavior(.basedOnSize)
        #if os(macOS)
        .focusable().focusEffectDisabled().onMoveCommand { step($0, shown) }
        .toolbar(removing: .sidebarToggle)
        #endif
        .navigationSplitViewColumnWidth(min: 220, ideal: 256, max: 340)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            HStack(spacing: 4) {
                SideRow(isOn: false) { window.showsSettings = true } content: { SideLabel(title: "Settings", symbol: "gearshape") }.accessibilityIdentifier("settings")
                HStack(spacing: 12) { SyncButton(); VaultFilter() }.labelStyle(.iconOnly).buttonStyle(.borderless).padding(.horizontal, 8)
            }
            .padding(10).background(Look.window)
        }
        .background(Look.window, ignoresSafeAreaEdges: .all)
        .ignoresSafeArea(.keyboard)
    }
    private func heading(_ t: String) -> some View { Text(t).font(.caption.weight(.medium)).foregroundStyle(Look.textFaint).padding(.leading, 12).padding(.top, 20).padding(.bottom, 6).accessibilityAddTraits(.isHeader) }
    private var search: some View {
        Button { window.showsPalette = true } label: {
            HStack(spacing: 8) {
                Image(systemName: "magnifyingglass")
                Text("Search").frame(maxWidth: .infinity, alignment: .leading)
                if let k = app.preferences.shortcuts[.palette] { Text(k.display).font(.caption) }
            }
            .foregroundStyle(Look.textFaint).fieldBox().contentShape(.rect)
        }
        .buttonStyle(.plain).accessibilityLabel("Search Everything").help("Search hosts, snippets and commands")
    }
    #if os(macOS)
    private func step(_ d: MoveCommandDirection, _ shown: [HomeSection]) {
        let all = parts.flatMap(\.sections).filter(shown.contains)
        guard window.selected == nil, let i = all.firstIndex(of: window.section), let next = all[safe: d == .down ? i + 1 : d == .up ? i - 1 : -1] else { return }
        window.go(next)
    }
    #endif
}
struct SideLabel: View {
    let title: String
    let symbol: String
    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: symbol).foregroundStyle(Look.textSoft).frame(width: 22)
            Text(title).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
struct SideRow<Content: View>: View {
    let isOn: Bool
    let press: () -> Void
    @ViewBuilder let content: Content
    @State private var isOver = false
    var body: some View {
        HStack(spacing: 8) { content }
            .fontWeight(isOn ? .medium : .regular).padding(.horizontal, 12).frame(minHeight: sideRowHeight)
            .background(isOn ? AnyShapeStyle(Look.hover) : isOver ? AnyShapeStyle(Look.hover.opacity(0.5)) : AnyShapeStyle(.clear), in: .rect(cornerRadius: 8))
            .contentShape(.rect(cornerRadius: 8)).onTapGesture(perform: press).onHover { isOver = $0 }
            .actsAsButton(press).accessibilityAddTraits(isOn ? .isSelected : [])
    }
}
#if os(macOS)
private let sideRowHeight = 36.0
#else
private let sideRowHeight = 44.0
#endif

struct BarItem<Content: View>: ToolbarContent {
    var placement = ToolbarItemPlacement.primaryAction
    @ViewBuilder let content: Content
    var body: some ToolbarContent { ToolbarItem(placement: placement) { content.padding(.horizontal, Self.space) }.sharedBackgroundVisibility(Self.glass) }
    #if os(iOS)
    @MainActor static var glass: Visibility { UIDevice.current.userInterfaceIdiom == .phone ? .automatic : .hidden }
    static var space: Double { 0 }
    #else
    static var glass: Visibility { .hidden }
    static var space: Double { 4 }
    #endif
}
struct BarButton: View {
    let title: String
    let symbol: String
    var isMain = false
    let press: () -> Void
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        if size == .compact { Button(title, systemImage: symbol, action: press) }
        else { Button(action: press) { Label(title, systemImage: symbol).labelStyle(.titleAndIcon) }.buttonStyle(BarStyle(isMain: isMain)).fixedSize() }
    }
}
struct BarMenu<Items: View>: View {
    let title: String
    let symbol: String
    var isMain = false
    @ViewBuilder let items: Items
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        if size == .compact { Menu(title, systemImage: symbol) { items }.menuIndicator(.hidden) }
        else if isMain { Menu { items } label: { Label(title, systemImage: symbol).labelStyle(.titleAndIcon) }.menuStyle(.button).menuIndicator(.hidden).buttonStyle(BarStyle(isMain: true)).fixedSize() }
        else { Menu(title, systemImage: symbol) { items }.labelStyle(.iconOnly).menuStyle(.button).menuIndicator(.hidden).buttonStyle(BarStyle()).fixedSize().help(title) }
    }
}
private struct BarStyle: ButtonStyle {
    var isMain = false
    func makeBody(configuration c: Configuration) -> some View { Shape(isMain: isMain, isPressed: c.isPressed) { c.label } }
    private struct Shape<L: View>: View {
        let isMain: Bool
        let isPressed: Bool
        @ViewBuilder let label: L
        @Environment(\.fill) private var fill
        @Environment(\.isEnabled) private var isEnabled
        @State private var isOver = false
        var body: some View {
            let shape = RoundedRectangle(cornerRadius: barHeight * 0.26, style: .continuous)
            label.font(.body.weight(.medium)).lineLimit(1).padding(.horizontal, 12).frame(minWidth: barHeight + 4, minHeight: barHeight, maxHeight: barHeight)
                .foregroundStyle(isMain ? fill.ink : Look.text)
                .background(isMain ? fill.color : isOver ? Look.hover : Look.raised, in: shape)
                .overlay { shape.fill(.black.opacity(isPressed ? 0.16 : isMain && isOver ? 0.08 : 0)).allowsHitTesting(false) }
                .overlay { if !isMain { shape.strokeBorder(Look.line).allowsHitTesting(false) } }
                .contentShape(shape).opacity(isEnabled ? 1 : 0.5).onHover { isOver = $0 }
        }
    }
}
#if os(macOS)
private let barHeight = 34.0
#else
private let barHeight = 36.0
#endif
private struct Searches: ViewModifier {
    @Binding var text: String
    @Environment(\.horizontalSizeClass) private var size
    func body(content: Content) -> some View {
        #if os(iOS)
        // A phone would hide the field until somebody pulls the page down.
        if size == .compact { content.searchable(text: $text, placement: .navigationBarDrawer(displayMode: .always)) } else { wide(content) }
        #else
        wide(content)
        #endif
    }
    private func wide(_ content: Content) -> some View { content.toolbar { BarItem { FilterField(prompt: "Filter", text: $text).frame(width: 220) } } }
}

#if os(iOS)
private struct NarrowShell: View {
    private enum Place: Hashable { case section(HomeSection), connections, more }
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var place = Place.section(.hosts)
    @State private var path: [HomeSection] = []
    private var first: [HomeSection] { Array(app.shownSections.prefix(3)) }
    var body: some View {
        ZStack {
            if window.tab != nil { terminal.transition(.move(edge: .trailing)) } else { tabs }
        }
        .animation(.snappy, value: window.tab == nil)
        .onAppear { show(window.section) }
        .onChange(of: window.section) { show(window.section) }
        .onChange(of: place) { if case .section(let s) = place { window.section = s } }
        .onChange(of: path) { if let s = path.last { window.section = s } }
    }
    private func show(_ s: HomeSection) {
        if first.contains(s) { place = .section(s) } else { (place, path) = (.more, [s]) }
    }
    private var tabs: some View {
        TabView(selection: $place) {
            ForEach(first.prefix(1)) { section($0) }
            SwiftUI.Tab("Connections", systemImage: "terminal", value: Place.connections) { NavigationStack { ConnectionsView() } }.badge(window.tabs.count)
            ForEach(first.dropFirst()) { section($0) }
            SwiftUI.Tab("More", systemImage: "ellipsis", value: Place.more) { more }
        }
        .tabBarMinimizeBehavior(.onScrollDown)
    }
    private func section(_ s: HomeSection) -> some SwiftUI.TabContent<Place> {
        SwiftUI.Tab(s.title, systemImage: s.symbol, value: Place.section(s)) { NavigationStack { HomeView(section: s) } }.badge(s == .monitor ? app.monitors.down : 0)
    }
    private var more: some View {
        NavigationStack(path: $path) {
            List {
                Section { ForEach(app.shownSections.dropFirst(3)) { s in NavigationLink(value: s) { Label { Text(s.title) } icon: { Image(systemName: s.symbol).foregroundStyle(Look.textSoft) } }.accessibilityIdentifier("section-\(s.rawValue)") } }
                Section {
                    Button { window.showsSettings = true } label: { Label("Settings", systemImage: "gearshape") }.accessibilityIdentifier("settings")
                    SyncButton()
                    VaultFilter()
                }
                .foregroundStyle(.primary)
            }
            .navigationTitle("More")
            .navigationDestination(for: HomeSection.self) { HomeView(section: $0) }
        }
    }
    private var terminal: some View {
        NavigationStack {
            OpenTab()
                .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Back", systemImage: "chevron.left", action: back).accessibilityIdentifier("back") } }
                .toolbarTitleMenu {
                    Section { ForEach(window.tabs) { t in Button(t.title.isEmpty ? "Terminal" : t.title, systemImage: t.id == window.selected ? "checkmark" : t.symbol) { window.select(t.id) } } }
                    Button("New Tab…", systemImage: "plus") { window.showsPalette = true }
                }
        }
        .sidePanel(window)
    }
    /// A log is no connection, so it does not stay open among them.
    private func back() {
        let log = window.tab?.log
        window.select(nil)
        if let log { window.closeTab(log.id) }
    }
}

private struct ConnectionsView: View {
    @Environment(WindowModel.self) private var window
    var body: some View {
        ZStack {
            if window.tabs.isEmpty {
                Nothing(title: "No Open Connections", symbol: "terminal", text: "Terminals and files that you open stay here until you close them.", button: "Connect…") { window.showsPalette = true }
            } else {
                List(window.tabs) { t in
                    Button { window.select(t.id) } label: { TabRow(tab: t, closes: false) }.foregroundStyle(.primary)
                        .swipeActions { Button("Close", systemImage: "xmark", role: .destructive) { window.closeTab(t.id) } }
                }
            }
        }
        .navigationTitle("Connections")
        .toolbar { ToolbarItem(placement: .primaryAction) { NewTabButton() } }
    }
}
#endif

struct HomeView: View {
    let section: HomeSection
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        ZStack {
            switch section {
            case .hosts: HostsView()
            case .dashboard: DashboardView()
            case .monitor: MonitorView()
            case .machines: MachinesView()
            case .files: FilesPage()
            case .keys: KeysView()
            case .forwarding: ForwardingView()
            case .snippets: SnippetsView()
            case .workspaces: WorkspacesView()
            case .knownHosts: KnownHostsView()
            case .logs: LogsView()
            }
        }
        .toolbarTitleDisplayMode(size == .compact ? .automatic : .inline)
        .onPage()
    }
}

private struct OpenTab: View {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        ZStack {
            switch window.tab?.content {
            case .terminal(let t): TerminalTabView(tab: t).id(t.id)
            case .files(let f): FilesView(tab: f).id(f.id)
            case .log(let l): SessionLogView(tab: l).id(l.id)
            case nil: Color.clear
            }
        }
        .navigationTitle(window.tab.map { $0.title.isEmpty ? "Terminal" : $0.title } ?? "").toolbarTitleDisplayMode(.inline)
        .toolbar { if let t = window.terminalTab { tools(t) } }
        .onPage()
        #if os(iOS)
        .toolbarColorScheme(darkBar, for: .navigationBar)
        #endif
    }
    /// On a phone the bar lies on the terminal and has to be readable there.
    private var darkBar: ColorScheme? {
        guard size == .compact, let s = window.terminalTab?.session else { return nil }
        return RGB(app.look(s).theme.background).light < 0.2 ? .dark : .light
    }
    @ToolbarContentBuilder private func tools(_ tab: TerminalTab) -> some ToolbarContent {
        if size != .compact {
            ToolbarItemGroup {
                tool("Split Right", "rectangle.split.2x1", .splitRight).disabled(tab.isFull)
                tool("Split Down", "rectangle.split.1x2", .splitDown).disabled(tab.isFull)
            }
            .sharedBackgroundVisibility(.hidden)
            if tab.sessions.count > 1 {
                ToolbarItemGroup {
                    toggle("Type in All Panes", "dot.radiowaves.left.and.right", .broadcast, on: tab.broadcast)
                    toggle("Focus Mode", "rectangle.leadinghalf.inset.filled", .focusMode, on: tab.focusMode)
                }
                .sharedBackgroundVisibility(.hidden)
            }
            if tab.session.hostId != nil { BarItem(placement: .automatic) { tool("Browse Files", "folder", .openFiles) } }
        }
        BarItem { Menu("More", systemImage: "ellipsis") { more(tab) }.menuIndicator(.hidden) }
        BarItem { toggle("Side Panel", "sidebar.right", .sidePanel, on: window.panel != nil) }
    }
    private func hint(_ title: String, _ c: AppCommand) -> String { title + (app.preferences.shortcuts[c].map { "  " + $0.display } ?? "") }
    private func tool(_ title: String, _ symbol: String, _ c: AppCommand) -> some View { Button(title, systemImage: symbol) { window.perform(c) }.help(hint(title, c)) }
    private func toggle(_ title: String, _ symbol: String, _ c: AppCommand, on: Bool) -> some View { Toggle(title, systemImage: symbol, isOn: Binding { on } set: { _ in window.perform(c) }).help(hint(title, c)) }
    @ViewBuilder private func more(_ tab: TerminalTab) -> some View {
        if size == .compact {
            Section {
                tool("Split Right", "rectangle.split.2x1", .splitRight).disabled(tab.isFull)
                tool("Split Down", "rectangle.split.1x2", .splitDown).disabled(tab.isFull)
                if tab.sessions.count > 1 {
                    toggle("Type in All Panes", "dot.radiowaves.left.and.right", .broadcast, on: tab.broadcast)
                    toggle("Focus Mode", "rectangle.leadinghalf.inset.filled", .focusMode, on: tab.focusMode)
                }
                if tab.session.hostId != nil { tool("Browse Files", "folder", .openFiles) }
            }
        }
        ForEach([AppCommand.find, .snippets, .history, .suggestCommand, .explainOutput, .typePassword, .uploadFile, .record, .share, .saveWorkspace, .reconnect], id: \.self) { c in
            if app.isAvailable(c) { Button(c == .record && tab.session.isRecording ? "Stop Logging" : c.title) { window.perform(c) } }
        }
        Menu("Theme of This Pane") {
            Button("Default") { tab.session.themeId = nil }
            ForEach(app.themes, id: \.name) { t in Button(t.name) { tab.session.themeId = app.library.themes.first { $0.value.name == t.name }?.id ?? t.name } }
        }
        if tab.session.hostId.flatMap({ app.library.host($0) })?.value.settings.protocol == .serial { Button("Send Break") { tab.session.sendBreak() } }
        if size == .compact { Button("Close", systemImage: "xmark", role: .destructive) { if let id = window.selected { window.closeTab(id) } } }
    }
}

extension View {
    /// Beside the terminal, or as a sheet on a phone. On the page inside the navigation stack, the iPad would lose
    /// the buttons at the top.
    fileprivate func sidePanel(_ window: WindowModel) -> some View {
        inspector(isPresented: Binding { window.panel != nil && window.terminalTab != nil } set: { if !$0 { window.panel = nil } }) {
            if let t = window.terminalTab { SidePanelView(tab: t).inspectorColumnWidth(min: 260, ideal: 300, max: 420) }
        }
    }
    func searches(_ text: Binding<String>) -> some View { modifier(Searches(text: text)) }
    func onPage() -> some View { modifier(OnPage()) }
}
private struct OnPage: ViewModifier {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @Environment(\.horizontalSizeClass) private var size
    func body(content: Content) -> some View {
        content.frame(maxWidth: .infinity, maxHeight: .infinity).background(Look.panel)
            #if os(macOS)
            .toolbarBackground(Look.panel, for: .windowToolbar).toolbarBackgroundVisibility(.visible, for: .windowToolbar)
            #endif
            .safeAreaInset(edge: .top, spacing: 0) { if size != .compact, app.preferences.tabs == .top, !window.tabs.isEmpty { TabStrip() } }
            .safeAreaInset(edge: .bottom, spacing: 0) { TransfersBar() }
    }
}

struct VaultFilter: View {
    @Environment(AppModel.self) private var app
    var body: some View {
        if app.library.vaults.count > 1 {
            Menu(app.library.hiddenVaults.isEmpty ? "All Vaults" : "\(app.library.vaults.count - app.library.hiddenVaults.count) Vaults", systemImage: "tray.2") {
                ForEach(app.library.vaults) { v in
                    Toggle(v.title, isOn: Binding { !app.library.hiddenVaults.contains(v.id) } set: { if $0 { app.library.hiddenVaults.remove(v.id) } else { app.library.hiddenVaults.insert(v.id) } })
                }
            }
            .menuIndicator(.hidden)
        }
    }
}

private struct SyncButton: View {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    var body: some View {
        if app.sync.route != .off {
            let (symbol, text, stuck): (String, String, Bool) = switch app.sync.phase {
            case .off: ("icloud.slash", "Not syncing", false)
            case .starting, .syncing: ("arrow.triangle.2.circlepath", "Syncing", false)
            case .upToDate: ("checkmark.icloud", "Up to date", false)
            case .offline: ("icloud.slash", "Offline", false)
            case .locked: ("lock.icloud", "Vault is locked", true)
            case .failed: ("exclamationmark.icloud", "Not syncing", true)
            }
            Button(text, systemImage: symbol) { if stuck { window.showsSettings = true } else { app.sync.syncNow() } }
                .foregroundStyle(stuck ? AnyShapeStyle(Look.warn) : AnyShapeStyle(.primary)).help(help)
        }
    }
    private var help: String {
        switch app.sync.phase {
        case .offline: "Changes are sent later."
        case .locked: "This device needs the key of your vault."
        case .failed(let e): e
        default: "Sync now"
        }
    }
}
