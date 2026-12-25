import AppLogic
import SwiftUI

struct SidePanelView: View {
    let tab: TerminalTab
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        @Bindable var window = window
        VStack(spacing: 0) {
            Picker("Panel", selection: $window.panel) {
                Image(systemName: "curlybraces").tag(SidePanel?.some(.snippets)).accessibilityLabel("Snippets")
                Image(systemName: "clock.arrow.circlepath").tag(SidePanel?.some(.history)).accessibilityLabel("History")
                if tab.session.hostId != nil { Image(systemName: "folder").tag(SidePanel?.some(.files)).accessibilityLabel("Files") }
                if app.account.isConfigured { Image(systemName: "person.2").tag(SidePanel?.some(.sharing)).accessibilityLabel("Sharing") }
            }
            .pickerStyle(.segmented).labelsHidden().padding(10)
            switch window.panel {
            case .history: HistoryPanel(session: tab.session).id(tab.active)
            case .files: PanelFiles(session: tab.session).id(tab.active)
            case .sharing: SharingPanel(session: tab.session)
            default: SnippetPanel()
            }
        }
        .padding(.top, size == .compact ? 14 : 0)
        .scrollContentBackground(.hidden).presentationDetents([.medium, .large]).presentationBackground(Look.panel)
    }
}

private extension View {
    /// `searchable` needs a navigation bar or a toolbar, and the panel has neither.
    func searchField(_ prompt: String, _ text: Binding<String>) -> some View {
        safeAreaInset(edge: .top, spacing: 0) { FilterField(prompt: prompt, text: text).padding(.horizontal, 10).padding(.bottom, 8) }
    }
    /// iOS leaves out the margin on the left here.
    @ViewBuilder func panelRow() -> some View {
        #if os(iOS)
        listRowInsets(EdgeInsets(top: 8, leading: 14, bottom: 8, trailing: 14)).listRowBackground(Color.clear)
        #else
        self
        #endif
    }
}

private struct SnippetPanel: View {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var search = ""
    @State private var edited: SnippetEntry?
    @Environment(\.horizontalSizeClass) private var size
    @State private var target = SnippetRequest.Target.session
    var body: some View {
        let list = app.library.snippets.filter { search.isEmpty || Fuzzy.score(search, $0.value.label) != nil || $0.value.script.localizedCaseInsensitiveContains(search) }
        List {
            if (window.terminalTab?.sessions.count ?? 0) > 1 || window.tabs.count > 1 {
                Picker("Run in", selection: $target) {
                    Text("This terminal").tag(SnippetRequest.Target.session)
                    if (window.terminalTab?.sessions.count ?? 0) > 1 { Text("All panes").tag(SnippetRequest.Target.panes) }
                    if window.tabs.count > 1 { Text("All tabs").tag(SnippetRequest.Target.tabs) }
                }
            }
            let folders = app.library.folders.filter { f in list.contains { $0.value.folderId == f.id } }
            ForEach(folders, id: \.id) { f in Section(f.value.label) { rows(list.filter { $0.value.folderId == f.id }) } }
            Section { rows(list.filter { s in !folders.contains { $0.id == s.value.folderId } }) }
        }
        .listStyle(.plain).searchField("Search snippets", $search)
        .overlay { if app.library.snippets.isEmpty { Nothing(title: "No Snippets", symbol: "curlybraces", text: "Save commands you use often.", button: "New Snippet") { add() } } }
        .safeAreaInset(edge: .bottom) { if !app.library.snippets.isEmpty { Button("New Snippet", systemImage: "plus", action: add).buttonStyle(.bordered).padding(8) } }
        .sheet(item: $edited) { SnippetEditor(entry: $0) }
    }
    private func add() { edited = .init(vaultId: personal, id: "", value: blankSnippet()) }
    private func run(_ s: SnippetEntry) {
        if size == .compact { window.panel = nil }
        app.start(snippet: s, in: window, target: target)
    }
    private func done() {
        if size == .compact { window.panel = nil }
        window.focusTerminal()
    }
    private func rows(_ l: [SnippetEntry]) -> some View {
        ForEach(l, id: \.id) { s in
            Button { run(s) } label: {
                VStack(alignment: .leading, spacing: 2) { Text(s.value.label).lineLimit(1); Text(s.value.script).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(2) }.frame(maxWidth: .infinity, alignment: .leading).contentShape(.rect)
            }
            .buttonStyle(.plain).panelRow()
            .contextMenu {
                Button("Run") { run(s) }
                Button("Insert") { window.session?.insert(s.value.script, run: false); done() }
                Button("Copy") { Clipboard.text = s.value.script }
                Button("Edit…") { edited = s }
            }
        }
    }
}

private struct HistoryPanel: View {
    let session: Session
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var search = ""
    @State private var everywhere = false
    @State private var list: [String] = []
    @State private var saved: SnippetEntry?
    @State private var clears = false
    @State private var imported = 0
    @Environment(\.horizontalSizeClass) private var size
    private func done() {
        if size == .compact { window.panel = nil }
        window.focusTerminal()
    }
    var body: some View {
        List {
            Toggle("From all hosts", isOn: $everywhere).panelRow()
            ForEach(list, id: \.self) { c in
                HStack {
                    Text(c).font(.callout.monospaced()).lineLimit(3).frame(maxWidth: .infinity, alignment: .leading)
                    Button { session.insert(c, run: false); done() } label: { Image(systemName: "text.insert") }.help("Insert").accessibilityLabel("Insert")
                    Button { session.insert(c, run: true); done() } label: { Image(systemName: "play.fill") }.help("Run").accessibilityLabel("Run")
                }
                .buttonStyle(.borderless).panelRow()
                .contextMenu { Button("Copy") { Clipboard.text = c }; Button("Save as Snippet…") { saved = .init(vaultId: personal, id: "", value: RootView.snippet(c)) } }
            }
            if session.hostId != nil, !session.isWatched, session.state == .connected, app.preferences.keepHistory {
                WorkButton("Add the Server’s History") {
                    let n = try await session.importHistory()
                    app.report(n == 0 ? "Nothing new was found" : "\(Words.count(n, "command")) added")
                    imported += 1
                }
                .help("Reads what the shell on the server remembers. Nothing is changed there.").panelRow()
            }
            if !list.isEmpty { Button("Clear History…", role: .destructive) { clears = true }.panelRow() }
        }
        .listStyle(.plain).searchField("Search commands", $search)
        .overlay { if list.isEmpty, search.isEmpty { Nothing(title: "No Commands Yet", symbol: "clock", text: app.preferences.keepHistory ? "Commands appear here when the shell reports them (shell integration)." : "Keeping commands is turned off in Settings.") } }
        .task(id: "\(search)\(everywhere)\(session.lastExit ?? 0)\(session.running == nil)\(imported)") { list = (try? app.core.searchCommands(hostId: everywhere ? nil : session.hostId, query: search, limit: 300)) ?? [] }
        .sheet(item: $saved) { SnippetEditor(entry: $0) }
        .confirmationDialog("Delete the remembered commands?", isPresented: $clears) {
            Button(everywhere ? "Of All Hosts" : "Of This Host", role: .destructive) { app.attempt { try app.core.clearCommands(hostId: everywhere ? nil : session.hostId) }; list = [] }
        }
    }
}

private struct SharingPanel: View {
    let session: Session
    @Environment(WindowModel.self) private var window
    var body: some View {
        if session.isWatched { Nothing(title: "Not Yours", symbol: "eye", text: "This terminal is shared with you.") } else {
            Nothing(title: session.sharing == nil ? "Not Shared" : "\(session.sharing!.people.count) Watching", symbol: "person.2", text: "Let others watch this terminal or type in it.", button: "Share…") { window.showsShare = true }
        }
    }
}

private struct PanelFiles: View {
    let session: Session
    @Environment(AppModel.self) private var app
    @State private var tab: FilesTab?
    var body: some View {
        if let tab { FilePaneView(pane: tab.right, tab: tab, narrow: true) } else {
            Color.clear.onAppear {
                let t = app.filesTab(host: session.hostId)
                if let d = session.directory { t.right.open(d) }
                tab = t
            }
        }
    }
}
