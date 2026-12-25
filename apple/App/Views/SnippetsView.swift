import AppLogic
import SwiftUI

struct SnippetsView: View {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var search = ""
    @State private var edited: SnippetEntry?
    @State private var folder: SnippetFolderEntry?
    @State private var folderName = ""
    @State private var deleting: (id: String, vault: String, name: String)?
    var body: some View {
        let all = app.library.snippets.filter { search.isEmpty || ($0.value.label + $0.value.script + $0.value.tags.joined()).localizedCaseInsensitiveContains(search) }
        ZStack {
            if app.library.snippets.isEmpty, app.library.folders.isEmpty {
                Nothing(title: "No Snippets", symbol: "curlybraces", text: "Commands and scripts you use often. Run them in a terminal or on many hosts at once.", button: "New Snippet…") { edited = .init(vaultId: personal, id: "", value: blankSnippet()) }
            } else {
                Page {
                    let loose = all.filter { s in !app.library.folders.contains { $0.id == s.value.folderId } }
                    if all.isEmpty, !search.isEmpty { Nothing(title: "Nothing Found", symbol: "magnifyingglass", text: "No snippet has these words in its name or its commands.").frame(minHeight: 260) }
                    if !loose.isEmpty { Heading("Snippets", loose.count); Cards(least: 280) { ForEach(loose) { row($0) } } }
                    ForEach(app.library.folders) { f in
                        let list = all.filter { $0.value.folderId == f.id }
                        if search.isEmpty || !list.isEmpty {
                            VStack(alignment: .leading, spacing: 12) {
                                Heading(f.value.label, list.count) {
                                    Menu { Button("Rename…") { folderName = f.value.label; folder = f }; Button("Delete…", role: .destructive) { deleting = (f.id, f.vaultId, f.value.label) } } label: { Dots() }.iconMenu().accessibilityLabel("Folder actions")
                                }
                                if list.isEmpty { Text("Drag snippets here.").foregroundStyle(Look.textFaint) } else { Cards(least: 280) { ForEach(list) { row($0) } } }
                            }
                            .contentShape(.rect).dropDestination(for: String.self) { ids, _ in move(ids, to: f) }
                        }
                    }
                }
            }
        }
        .navigationTitle("Snippets")
        .toolbar {
            BarItem { BarButton(title: "New Folder", symbol: "folder.badge.plus") { folderName = ""; folder = .init(vaultId: personal, id: "", value: blankSnippetFolder()) } }
            BarItem { BarButton(title: "New Snippet", symbol: "plus", isMain: true) { edited = .init(vaultId: personal, id: "", value: blankSnippet()) }.accessibilityIdentifier("new-snippet") }
        }
        .searches($search)
        .sheet(item: $edited) { SnippetEditor(entry: $0) }
        .alert(folder?.id.isEmpty == true ? "New Folder" : "Rename Folder", isPresented: Binding { folder != nil } set: { if !$0 { folder = nil } }) {
            TextField("Name", text: $folderName)
            Button("Cancel", role: .cancel) {}
            Button("Save") {
                guard var f = folder, !folderName.isEmpty else { return }
                f.value.label = folderName
                app.change([.snippetFolder]) { _ = try app.core.saveSnippetFolder(vaultId: f.vaultId, id: f.id.isEmpty ? nil : f.id, value: f.value) }
            }
        }
        .confirmationDialog("Delete “\(deleting?.name ?? "")”?", isPresented: Binding { deleting != nil } set: { if !$0 { deleting = nil } }, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { if let d = deleting { app.change([.snippet, .snippetFolder]) { try app.core.delete(vaultId: d.vault, id: d.id, withContents: false) } } }
        } message: { Text("Snippets in a folder are kept.") }
    }
    private func move(_ ids: [String], to f: SnippetFolderEntry) -> Bool {
        app.change([.snippet]) {
            for s in app.library.snippets where ids.contains(s.id) && s.vaultId == f.vaultId {
                var v = s.value
                v.folderId = f.id
                _ = try app.core.saveSnippet(vaultId: s.vaultId, id: s.id, value: v)
            }
        }
        return true
    }
    private func row(_ s: SnippetEntry) -> some View {
        ItemCard(title: s.value.label, detail: s.value.script.replacingOccurrences(of: "\n", with: "  "), isCode: true) { edited = s } mark: { Badge(color: "#4F566E", size: Look.icon) { Image(systemName: "curlybraces") } } extra: {
            ForEach(s.value.tags.prefix(2), id: \.self) { TagLabel(text: $0) }
            Button { app.start(snippet: s, in: window, target: .hosts) } label: { Image(systemName: "play.fill").foregroundStyle(Look.textSoft) }.buttonStyle(.borderless).help("Run on hosts").accessibilityLabel("Run on hosts")
        } items: {
            Button("Run on Hosts…", systemImage: "play") { window.snippetRequest = nil; app.start(snippet: s, in: window, target: .hosts) }
            Button("Edit…", systemImage: "pencil") { edited = s }
            Button("Copy", systemImage: "doc.on.doc") { Clipboard.text = s.value.script }
            Button("Duplicate", systemImage: "plus.square.on.square") { var v = s.value; v.label += " copy"; app.change([.snippet]) { _ = try app.core.saveSnippet(vaultId: s.vaultId, id: nil, value: v) } }
            VaultMoves(ids: [s.id], from: s.vaultId)
            Divider()
            Button("Delete…", systemImage: "trash", role: .destructive) { deleting = (s.id, s.vaultId, s.value.label) }
        }
        .draggable(s.id)
    }
}

struct SnippetEditor: View {
    @State var entry: SnippetEntry
    @Environment(AppModel.self) private var app
    @State private var tags = ""
    @State private var hosts = Set<String>()
    @State private var search = ""
    var body: some View {
        Editor(title: entry.id.isEmpty ? "New Snippet" : entry.value.label, canSave: !entry.value.label.isEmpty && !entry.value.script.isEmpty, height: 640, action: save) {
            Section {
                FormField("Name", text: $entry.value.label).accessibilityIdentifier("snippet-name")
                if entry.id.isEmpty { VaultPicker(vault: $entry.vaultId) }
            }
            Section {
                TextEditor(text: $entry.value.script).font(.body.monospaced()).frame(minHeight: 130).plainTyping().accessibilityIdentifier("snippet-script")
                let v = snippetVariables(script: entry.value.script)
                if !v.isEmpty { Text("Asks for: " + v.map(\.name).joined(separator: ", ")).font(.callout).foregroundStyle(.secondary) }
            } header: { Text("Commands") } footer: { Hint("Write {{name}} or {{name:default}} for something to fill in each time.") }
            MoreOptions(isUsed: entry.value.pasteOnly || entry.value.folderId != nil || !entry.value.tags.isEmpty || !entry.value.targetHostIds.isEmpty) {
                Section {
                    Toggle("Only insert, do not run", isOn: $entry.value.pasteOnly)
                    Picker("Folder", selection: $entry.value.folderId) { Text("None").tag(String?.none); ForEach(app.library.folders.filter { $0.vaultId == entry.vaultId }) { Text($0.value.label).tag(String?.some($0.id)) } }
                    FormField("Tags", text: $tags, prompt: Text("Separated by commas")).plainTyping()
                    Fold("Hosts to Run It On", symbol: "server.rack", summary: hosts.isEmpty ? "Asked" : "\(hosts.count)") { TextField("Search", text: $search).plainTyping(); HostChecklist(chosen: $hosts, search: search) }
                }
            }
        }
        .onAppear { (tags, hosts) = (entry.value.tags.joined(separator: ", "), Set(entry.value.targetHostIds)) }
    }
    private func save() -> Bool {
        entry.value.tags = tags.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        entry.value.targetHostIds = hosts.sorted()
        return app.attempt { _ = try app.core.saveSnippet(vaultId: entry.vaultId, id: entry.id.isEmpty ? nil : entry.id, value: entry.value) } != nil
    }
}

struct SnippetRequestView: View {
    @Bindable var request: SnippetRequest
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var search = ""
    var body: some View {
        Editor(title: request.isFree ? "Run a Command" : request.label, save: request.pasteOnly && request.target != .hosts ? "Insert" : "Run", canSave: !request.command.isEmpty && (request.target != .hosts || !request.hosts.isEmpty), action: {
            app.run(request, in: window)
            return true
        }) {
            if request.isFree { Section("Command") { TextEditor(text: $request.script).font(.body.monospaced()).frame(minHeight: 70).plainTyping() } }
            if !request.variables.isEmpty {
                Section("Fill In") { ForEach(request.variables, id: \.name) { v in TextField(v.name, text: Binding { request.values[v.name] ?? "" } set: { request.values[v.name] = $0 }).plainTyping() } }
            }
            if !request.isFree { Section("Command") { Text(request.command).font(.callout.monospaced()).textSelection(.enabled) } }
            if isDestructiveCommand(command: request.command) { Label("This can delete or overwrite something.", systemImage: "exclamationmark.triangle.fill").foregroundStyle(Look.warn) }
            if window.session != nil {
                Picker("Run in", selection: $request.target) {
                    Text("This terminal").tag(SnippetRequest.Target.session); Text("All panes").tag(SnippetRequest.Target.panes); Text("All tabs").tag(SnippetRequest.Target.tabs); Text("Hosts, without a terminal").tag(SnippetRequest.Target.hosts)
                }
            }
            if request.target == .hosts { Section("Hosts") { TextField("Search", text: $search).plainTyping(); HostChecklist(chosen: $request.hosts, search: search) } }
        }
    }
}

struct HostRunView: View {
    let run: HostRun
    @Environment(AppModel.self) private var app
    @State private var open = Set<String>()
    var body: some View {
        Panel(title: run.label.isEmpty ? "Command" : run.label, width: 680, height: 600) {
            List {
                Text(run.command).font(.callout.monospaced()).textSelection(.enabled)
                Section(run.isRunning ? "Running…" : run.failures == 0 ? "Done on all hosts" : "\(run.failures) failed") {
                    ForEach(run.hosts) { h in
                        DisclosureGroup(isExpanded: Binding { open.contains(h.id) || run.hosts.count == 1 } set: { if $0 { open.insert(h.id) } else { open.remove(h.id) } }) {
                            if case .done(let o)? = run.results[h.id] {
                                Text(o.text.isEmpty ? "No output" : o.text).font(.caption.monospaced()).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                                Button("Copy") { Clipboard.text = o.text }
                            }
                        } label: { HStack { status(run.results[h.id]); Text(h.value.title); Spacer(); note(run.results[h.id]) } }
                    }
                }
            }
            .safeAreaInset(edge: .bottom) { if run.isRunning { Button("Stop") { run.cancel() }.padding() } }
            .overlay { if let q = app.prompts.question(for: nil) { QuestionCard(question: q).id(q.id) } }
        }
    }
    @ViewBuilder private func status(_ r: HostRun.Result?) -> some View {
        switch r {
        case .running: ProgressView().controlSize(.small)
        case .done(let o): Image(systemName: o.code == 0 ? "checkmark.circle.fill" : "exclamationmark.circle.fill").foregroundStyle(o.code == 0 ? Look.ok : Look.warn)
        case .failed: Image(systemName: "xmark.circle.fill").foregroundStyle(Look.bad)
        default: Image(systemName: "clock").foregroundStyle(.secondary)
        }
    }
    @ViewBuilder private func note(_ r: HostRun.Result?) -> some View {
        switch r {
        case .done(let o): if let c = o.code, c != 0 { Text("Code \(c)").foregroundStyle(.secondary) }
        case .failed(let e): Text(e).font(.caption).foregroundStyle(.secondary).lineLimit(2)
        default: EmptyView()
        }
    }
}

struct WorkspacesView: View {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var search = ""
    @State private var renamed: WorkspaceEntry?
    @State private var name = ""
    @State private var deleting: WorkspaceEntry?
    var body: some View {
        let list = app.library.workspaces.filter { search.isEmpty || $0.value.label.localizedCaseInsensitiveContains(search) }
        ZStack {
            if app.library.workspaces.isEmpty { Nothing(title: "No Workspaces", symbol: "rectangle.split.2x2", text: "Split a tab into several terminals, then choose “Save Workspace” to open them all together again.") } else {
                Page {
                    Heading("Workspaces", list.count)
                    Cards(least: 280) {
                        ForEach(list) { w in
                            ItemCard(title: w.value.label, detail: w.value.panes.map { p in p.title.isEmpty ? p.hostId.flatMap { app.library.host($0)?.value.title } ?? "Terminal" : p.title }.joined(separator: ", ")) { window.open(w.value, id: w.id) } mark: { Badge(color: "#2B6F86", size: Look.icon) { Image(systemName: "rectangle.split.2x2.fill") } } extra: {} items: {
                                Button("Open", systemImage: "terminal") { window.open(w.value, id: w.id) }
                                Button("Open as a Copy", systemImage: "plus.square.on.square") { window.open(w.value, id: nil) }
                                Button("Rename…", systemImage: "pencil") { name = w.value.label; renamed = w }
                                VaultMoves(ids: [w.id], from: w.vaultId)
                                Divider()
                                Button("Delete…", systemImage: "trash", role: .destructive) { deleting = w }
                            }
                        }
                    }
                }
            }
        }
        .searches($search).navigationTitle("Workspaces")
        .alert("Rename Workspace", isPresented: Binding { renamed != nil } set: { if !$0 { renamed = nil } }) {
            TextField("Name", text: $name)
            Button("Cancel", role: .cancel) {}
            Button("Save") { if var w = renamed, !name.isEmpty { w.value.label = name; app.change([.workspace]) { _ = try app.core.saveWorkspace(vaultId: w.vaultId, id: w.id, value: w.value) } } }
        }
        .confirmationDialog("Delete “\(deleting?.value.label ?? "")”?", isPresented: Binding { deleting != nil } set: { if !$0 { deleting = nil } }, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { if let w = deleting { app.change([.workspace]) { try app.core.delete(vaultId: w.vaultId, id: w.id, withContents: false) } } }
        } message: { Text("Its hosts are kept.") }
    }
}

struct KnownHostsView: View {
    @Environment(AppModel.self) private var app
    @State private var search = ""
    @State private var selection = Set<String>()
    @State private var asks = false
    @State private var picks = false
    @State private var host: HostEntry?
    var body: some View {
        let list = app.library.knownHosts.filter { search.isEmpty || ($0.value.address + $0.value.fingerprint).localizedCaseInsensitiveContains(search) }
        ZStack {
            if app.library.knownHosts.isEmpty { Nothing(title: "Empty", symbol: "checkmark.shield", text: "The keys of servers you trusted are kept here. If one changes, you are warned.") } else {
                List(list, selection: $selection) { k in
                    HStack(spacing: 12) {
                        KindMark(symbol: "checkmark.shield", size: 30)
                        VStack(alignment: .leading, spacing: 2) { Text(k.value.address).fontWeight(.medium); Text(k.value.algorithm + "  " + k.value.fingerprint).font(.caption.monospaced()).foregroundStyle(Look.textSoft).lineLimit(1).truncationMode(.middle) }
                    }
                    .padding(.vertical, 3).tag(k.id)
                        .contextMenu {
                            Button("Make a Host") {
                                var h = blankHost()
                                if let t = QuickTarget(k.value.address) { h = t.host } else { h.address = k.value.address }
                                host = .init(vaultId: personal, id: "", value: h)
                            }
                            Button("Copy Public Key") { Clipboard.text = k.value.publicKey }
                            Button("Forget…", role: .destructive) { selection = [k.id]; asks = true }
                        }
                }
                .onPaper()
            }
        }
        .navigationTitle("Known Hosts")
        .toolbar {
            if !selection.isEmpty { BarItem { BarButton(title: "Forget \(selection.count)…", symbol: "trash") { asks = true } } }
            #if os(iOS)
            if !app.library.knownHosts.isEmpty { ToolbarItem { EditButton() } }
            #endif
            BarItem { BarButton(title: "Import", symbol: "square.and.arrow.down") { picks = true } }
        }
        .searches($search)
        .sheet(item: $host) { HostEditor(entry: $0) }
        .fileImporter(isPresented: $picks, allowedContentTypes: [.item]) { r in
            guard case .success(let u) = r else { return }
            app.attempt {
                let p = try app.core.previewImport(vaultId: personal, files: [u.lastPathComponent: u.contents()], password: nil)
                guard p.summary().apps == ["known hosts"] else { return app.report("This is no file with known hosts.") }
                try app.core.finishImport(vaultId: personal, preview: p)
                app.library.refresh([.knownHost])
                app.report("\(p.summary().knownHosts) servers added")
            }
        }
        .confirmationDialog("Forget \(selection.count == 1 ? "this server" : "\(selection.count) servers")?", isPresented: $asks, titleVisibility: .visible) {
            Button("Forget", role: .destructive) {
                let l = app.library.knownHosts.filter { selection.contains($0.id) }
                app.change([.knownHost]) { for k in l { try app.core.delete(vaultId: k.vaultId, id: k.id, withContents: false) } }
                selection = []
            }
        } message: { Text("You will be asked again at the next connection.") }
    }
}
