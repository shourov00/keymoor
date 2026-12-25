import AppLogic
import QuickLook
import SwiftUI
import UniformTypeIdentifiers

struct FilesPage: View {
    @Environment(WindowModel.self) private var window
    @State private var tab: FilesTab?
    var body: some View {
        ZStack { if let tab { FilesView(tab: tab) } }
            .navigationTitle(HomeSection.files.title)
            .onAppear { tab = window.filesPage() }
    }
}

struct FilesView: View {
    let tab: FilesTab
    var body: some View {
        GeometryReader { g in
            if g.size.width > 620 {
                HStack(spacing: 0) { FilePaneView(pane: tab.left, tab: tab); Divider(); FilePaneView(pane: tab.right, tab: tab) }
            } else {
                @Bindable var tab = tab
                VStack(spacing: 0) {
                    Picker("Side", selection: $tab.activeRight) { Text(tab.left.title).tag(false); Text(tab.right.asksWhose ? "Server" : tab.right.title).tag(true) }.pickerStyle(.segmented).labelsHidden().padding(.horizontal, 12).padding(.top, 8)
                    FilePaneView(pane: tab.active, tab: tab).id(tab.active.id)
                }
            }
        }
    }
}

private struct WhoseFiles: View {
    let pane: FilePane
    @Environment(AppModel.self) private var app
    @State private var search = ""
    var body: some View {
        let lib = app.library
        let all = search.isEmpty ? lib.hosts.filter { !lib.hiddenVaults.contains($0.vaultId) }.sorted { $0.value.title.localizedStandardCompare($1.value.title) == .orderedAscending } : lib.hosts(in: nil, search: search)
        let hosts = all.filter { [nil, .ssh, .mosh].contains($0.value.settings.protocol) }
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Choose a Server").font(.headline)
                Text("Its files open here. Drag them across to copy.").font(.callout).foregroundStyle(Look.textSoft)
            }
            if app.library.hosts.count > 6 { FilterField(prompt: "Find a host", text: $search) }
            ScrollView {
                LazyVStack(spacing: 10) {
                    ForEach(hosts) { h in
                        HStack(spacing: 14) {
                            HostIcon(host: h.value)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(h.value.title).fontWeight(.medium).lineLimit(1)
                                Text(h.value.address).font(.callout).foregroundStyle(Look.textSoft).lineLimit(1)
                            }
                            Spacer(minLength: 0)
                            Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Look.textFaint)
                        }
                        .padding(Look.gap).pressCard()
                        .onTapGesture { pane.switchTo(host: h.id) }.actsAsButton { pane.switchTo(host: h.id) }.accessibilityIdentifier("files-\(h.value.title)")
                    }
                }
            }
            if hosts.isEmpty { Text(app.library.hosts.isEmpty ? "Add a host first, on the Hosts page." : "No host fits.").foregroundStyle(Look.textSoft) }
        }
        .padding(.horizontal, 24).padding(.vertical, 20).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

struct FileDrag: Codable, Transferable {
    var pane: UUID
    var paths: [String]
    static var transferRepresentation: some TransferRepresentation { CodableRepresentation(contentType: .appFiles) }
}
extension UTType { static let appFiles = UTType(exportedAs: "app.internal.files") }

struct FilePaneView: View {
    @Bindable var pane: FilePane
    let tab: FilesTab
    /// In the side panel: one column, and copying goes to a place the user picks.
    var narrow = false
    @Environment(AppModel.self) private var app
    @State private var address = ""
    @State private var asksName: NameKind?
    @State private var name = ""
    @State private var renamed: FileEntry?
    @State private var deleting: [FileEntry] = []
    @State private var info: FileEntry?
    @State private var edit: RemoteEdit?
    @State private var preview: URL?
    @State private var picksUpload = false
    @State private var picksFolder = false
    @State private var target = false
    @State private var width = 0.0
    private enum NameKind { case folder, file }

    var body: some View {
        VStack(spacing: 0) {
            if !pane.asksWhose { top; Divider() }
            if pane.asksWhose { WhoseFiles(pane: pane) } else if let e = pane.error { problem(e) } else if !pane.isOpen { opening } else { list }
            if !pane.selected.isEmpty { bottom }
        }
        .onGeometryChange(for: Double.self) { $0.size.width } action: { width = $0 }
        .overlay { if target { DropHint(text: "Copy into this folder") } }
        .overlay { if let q = app.prompts.question(for: pane.id) { QuestionCard(question: q).id(q.id) } }
        .dropDestination(for: FileDrag.self) { l, _ in l.reduce(false) { drop($1, into: pane.path) || $0 } } isTargeted: { target = $0 }
        .simultaneousGesture(TapGesture().onEnded { tab.activeRight = pane === tab.right })
        .onChange(of: pane.path, initial: true) { address = pane.path }
        .onDrop(of: [.fileURL], isTargeted: nil) { providers in
            for p in providers { _ = p.loadObject(ofClass: URL.self) { u, _ in if let u { Task { @MainActor in app.transfers.upload([u], to: pane) } } } }
            return true
        }
        .alert(asksName == .folder ? "New Folder" : "New File", isPresented: Binding { asksName != nil } set: { if !$0 { asksName = nil } }) {
            TextField("Name", text: $name).plainTyping()
            Button("Cancel", role: .cancel) {}
            Button("Create") { [asksName] in if !name.isEmpty, !name.contains("/") { asksName == .file ? pane.makeFile(name) : pane.makeFolder(name) } }
        }
        .alert("Rename", isPresented: Binding { renamed != nil } set: { if !$0 { renamed = nil } }) {
            TextField("Name", text: $name).plainTyping()
            Button("Cancel", role: .cancel) {}
            Button("Rename") { [renamed] in if let renamed { pane.rename(renamed, to: name) } }
        }
        .confirmationDialog(deleting.count == 1 ? "Delete “\(deleting[0].name)”?" : "Delete \(deleting.count) items?", isPresented: Binding { !deleting.isEmpty } set: { if !$0 { deleting = [] } }, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { [deleting] in pane.delete(deleting) }
        } message: { Text(pane.isLocal && isMac ? "It goes to the Trash." : "Folders are deleted with everything in them. This cannot be undone.") }
        .sheet(item: Binding { info.map(Shown.init) } set: { info = $0?.entry }) { FileInfoView(entry: $0.entry, pane: pane) }
        .sheet(item: $edit) { FileEditor(edit: $0) }
        .quickLookPreview($preview)
        .fileImporter(isPresented: $picksUpload, allowedContentTypes: [.item, .folder], allowsMultipleSelection: true) { if case .success(let l) = $0 { app.transfers.upload(l, to: pane) } }
        .background {
            Color.clear.fileImporter(isPresented: $picksFolder, allowedContentTypes: [.folder]) { r in
                guard case .success(let folder) = r else { return }
                let opened = folder.startAccessingSecurityScopedResource()
                let items = pane.selected.compactMap { app.transfers.download($0, from: pane, to: folder.appending(path: $0.name)) }
                Task {
                    while items.contains(where: { !$0.isOver }) { try? await Task.sleep(for: .milliseconds(300)) }
                    if opened { folder.stopAccessingSecurityScopedResource() }
                }
            }
        }
    }
    private struct Shown: Identifiable { let entry: FileEntry; var id: String { entry.path } }
    private var isMac: Bool {
        #if os(macOS)
        true
        #else
        false
        #endif
    }
    private var canCopy: Bool { !narrow && tab.left.isOpen && tab.right.isOpen }
    private var other: FilePane { pane === tab.right ? tab.left : tab.right }

    private var top: some View {
        VStack(spacing: 10) {
            HStack(spacing: 10) {
                if !narrow {
                    Menu {
                        Button("This Device") { pane.switchTo(host: nil) }
                        Section("Hosts") { ForEach(app.library.hosts.filter { [nil, .ssh, .mosh].contains($0.value.settings.protocol) }) { h in Button(h.value.title) { pane.switchTo(host: h.id) } } }
                    } label: { Label(pane.title + (pane.asRoot ? " (root)" : ""), systemImage: pane.isLocal ? (isMac ? "laptopcomputer" : "ipad") : "server.rack").lineLimit(1) }.fixedSize()
                }
                Spacer(minLength: 0)
                HStack(spacing: 6) { Image(systemName: "line.3.horizontal.decrease").foregroundStyle(Look.textFaint); TextField("Filter", text: $pane.filter).textFieldStyle(.plain).plainTyping() }.fieldBox().frame(maxWidth: 220)
                Menu {
                    Button("New Folder…") { name = ""; asksName = .folder }
                    Button("New File…") { name = ""; asksName = .file }
                    Button("Upload…") { picksUpload = true }
                    Divider()
                    Picker("Sort by", selection: $pane.sort) { Text("Name").tag(FileSort.name); Text("Size").tag(FileSort.size); Text("Changed").tag(FileSort.modified); Text("Kind").tag(FileSort.kind) }
                    Toggle("Ascending", isOn: $pane.ascending)
                    @Bindable var app = app
                    Toggle("Hidden Files", isOn: $app.preferences.showHiddenFiles)
                    if let h = pane.hostId { Divider(); Button(pane.asRoot ? "Reopen as Normal User" : "Reopen as root (sudo)") { pane.switchTo(host: h, asRoot: !pane.asRoot) } }
                } label: { Image(systemName: "ellipsis.circle") }.iconMenu().accessibilityLabel("More")
            }
            HStack(spacing: 12) {
                Button { pane.goBack() } label: { Image(systemName: "chevron.left") }.disabled(pane.history.isEmpty).accessibilityLabel("Back")
                Button { pane.goUp() } label: { Image(systemName: "arrow.up") }.disabled(pane.parent == nil).accessibilityLabel("Folder above")
                TextField("Folder", text: $address).textFieldStyle(.plain).plainTyping().onSubmit { pane.open(address) }.fieldBox()
                Button { pane.reload() } label: { Image(systemName: "arrow.clockwise") }.accessibilityLabel("Reload")
                if pane.loading { ProgressView().controlSize(.small) }
            }
            .buttonStyle(.borderless)
        }
        .padding(.horizontal, 16).padding(.vertical, 12)
    }
    private var showsDate: Bool { !narrow && width > 400 }
    private var showsRights: Bool { !narrow && width > 680 }
    /// Next to another half the names need the room more than the time does.
    private var showsTime: Bool { width > 560 }
    private var dateWidth: Double { showsTime ? 158 : 92 }
    private var columns: some View {
        HStack(spacing: 14) {
            column("Name", .name).frame(maxWidth: .infinity, alignment: .leading)
            if showsRights { Text("Rights").frame(width: 92, alignment: .leading) }
            if showsDate { column("Changed", .modified).frame(width: dateWidth, alignment: .leading) }
            column("Size", .size).frame(width: 66, alignment: .trailing)
        }
        .font(.caption.weight(.medium)).foregroundStyle(Look.textFaint).padding(.horizontal, 10).frame(height: 34)
    }
    private func column(_ title: String, _ sort: FileSort) -> some View {
        Button { if pane.sort == sort { pane.ascending.toggle() } else { (pane.sort, pane.ascending) = (sort, sort == .name) } } label: {
            HStack(spacing: 4) {
                Text(title)
                if pane.sort == sort { Image(systemName: pane.ascending ? "chevron.up" : "chevron.down").imageScale(.small) }
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain).accessibilityHint("Sorts by it")
    }
    private func problem(_ e: String) -> some View {
        ContentUnavailableView { Label("Not Possible", systemImage: "exclamationmark.triangle") } description: { Text(e) } actions: { Button("Try Again") { pane.reload() }; Button("Start Folder") { pane.open(nil) } }.frame(maxHeight: .infinity)
    }
    private var opening: some View {
        VStack(spacing: 8) { ProgressView(); ForEach(Array(pane.steps.suffix(4).enumerated()), id: \.offset) { _, s in Text(s).font(.callout).foregroundStyle(.secondary) } }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }
    private var list: some View {
        VStack(spacing: 0) {
            if !narrow, width > 400 { columns; Divider() }
            files
        }
    }
    private var files: some View {
        List(selection: $pane.selection) {
            ForEach(pane.shown, id: \.path) { e in
                row(e).tag(e.path)
                    .draggable(FileDrag(pane: pane.id, paths: pane.selection.contains(e.path) ? Array(pane.selection) : [e.path]))
                    .dropDestination(for: FileDrag.self) { l, _ in e.isFolder && l.reduce(false) { drop($1, into: e.path) || $0 } }
            }
        }
        .listStyle(.plain)
        .contextMenu(forSelectionType: String.self) { menu($0) } primaryAction: { paths in if let e = pane.entries.first(where: { paths.contains($0.path) }) { activate(e) } }
        .overlay { if pane.shown.isEmpty, !pane.loading { Text(pane.filter.isEmpty ? "Empty folder" : "Nothing fits the filter").foregroundStyle(.secondary) } }
        .refreshable { pane.reload() }
    }
    private func row(_ e: FileEntry) -> some View {
        let changed = e.modified.map { Date(timeIntervalSince1970: Double($0)).formatted(date: .abbreviated, time: showsTime || !showsDate ? .shortened : .omitted) } ?? ""
        return HStack(spacing: 14) {
            HStack(spacing: 12) {
                Image(systemName: e.isFolder ? "folder.fill" : symbol(e)).foregroundStyle(e.isFolder ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary)).frame(width: 22)
                VStack(alignment: .leading, spacing: 2) {
                    Text(e.name).lineLimit(1).truncationMode(.middle)
                    if let l = e.linkTarget { Text("→ " + l).font(.caption2).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle) }
                    else if !narrow, !showsDate, !changed.isEmpty { Text(changed).font(.caption2).foregroundStyle(.secondary).lineLimit(1) }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if showsRights { Text(e.permissions).font(.caption.monospaced()).foregroundStyle(.tertiary).lineLimit(1).frame(width: 92, alignment: .leading) }
            if showsDate { Text(changed).font(.caption).monospacedDigit().foregroundStyle(.secondary).lineLimit(1).frame(width: dateWidth, alignment: .leading) }
            Text(e.isFolder ? "–" : e.size.bytes).font(.caption).monospacedDigit().foregroundStyle(.secondary).lineLimit(1).frame(width: 66, alignment: .trailing)
        }
        .contentShape(.rect)
        #if os(iOS)
        .listRowInsets(EdgeInsets(top: 8, leading: 14, bottom: 8, trailing: 14))
        // Without a mouse there is no double click.
        .onTapGesture { if pane.selection.isEmpty { activate(e) } else if !pane.selection.insert(e.path).inserted { pane.selection.remove(e.path) } }
        #endif
    }
    private func symbol(_ e: FileEntry) -> String {
        if e.kind == .symlink { return "arrowshape.turn.up.right" }
        guard let t = UTType(filenameExtension: (e.name as NSString).pathExtension) else { return "doc" }
        return t.conforms(to: .image) ? "photo" : t.conforms(to: .archive) ? "doc.zipper" : t.conforms(to: .audiovisualContent) ? "film" : t.conforms(to: .text) || t.conforms(to: .sourceCode) ? "doc.text" : "doc"
    }
    private func activate(_ e: FileEntry) { if e.isFolder { pane.activate(e) } else { open(e) } }
    @ViewBuilder private func menu(_ paths: Set<String>) -> some View {
        let l = pane.entries.filter { paths.contains($0.path) }
        if let e = l.first {
            if l.count == 1 {
                Button("Open") { activate(e) }
                if !e.isFolder { Button("Preview") { show(e) }; Button("Edit") { editHere(e) } }
            }
            if canCopy { Button("Copy to \(other.title)") { app.transfers.copy(l, from: pane, to: other) } }
            if !pane.isLocal { Button("Download…") { pane.selection = paths; picksFolder = true } }
            Button("Copy Path") { Clipboard.text = l.map(\.path).joined(separator: "\n") }
            #if os(macOS)
            if pane.isLocal { Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting(l.map { URL(fileURLWithPath: $0.path) }) } }
            #endif
            Divider()
            if l.count == 1 { Button("Rename…") { name = e.name; renamed = e }; Button("Info and Permissions…") { info = e } }
            #if os(iOS)
            Button("Select") { pane.selection.formUnion(paths) }
            #endif
            Button("Delete…", role: .destructive) { deleting = l }
        } else {
            Button("New Folder…") { name = ""; asksName = .folder }
            Button("Upload…") { picksUpload = true }
        }
    }
    private var bottom: some View {
        let l = pane.selected
        return HStack {
            Text("\(l.count) selected · \(l.reduce(0) { $0 + $1.size }.bytes)").font(.caption).foregroundStyle(.secondary).lineLimit(1)
            Spacer()
            if canCopy { Button("Copy to \(other.title)") { app.transfers.copy(l, from: pane, to: other) }.lineLimit(1) }
            if !pane.isLocal { Button("Download…") { picksFolder = true } }
            Button { deleting = l } label: { Image(systemName: "trash") }.accessibilityLabel("Delete")
            Button("Done") { pane.selection = [] }
        }
        .controlSize(.regular).padding(.horizontal, 16).padding(.vertical, 10).background(.bar)
    }
    private func drop(_ d: FileDrag, into folder: String) -> Bool {
        guard let from = [tab.left, tab.right].first(where: { $0.id == d.pane }) else { return false }
        let l = from.entries.filter { d.paths.contains($0.path) }
        if from !== pane { app.transfers.copy(l, from: from, to: pane, folder: folder); return true }
        // Within one side, dropping on a folder moves.
        guard folder != pane.path, !d.paths.contains(folder) else { return false }
        pane.change { p in
            for e in l {
                let to = (folder as NSString).appendingPathComponent(e.name)
                if let r = p.remote {
                    if try await r.exists(path: to) { throw FileProblem.exists(e.name) }
                    try await r.rename(from: e.path, to: to)
                } else { try FileManager.default.moveItem(atPath: e.path, toPath: to) }
            }
        }
        return true
    }

    private func open(_ e: FileEntry) {
        #if os(macOS)
        if pane.isLocal { NSWorkspace.shared.open(URL(fileURLWithPath: e.path)); return }
        if app.preferences.editorPrefersSystem { OutsideEdit.open(e, pane, app); return }
        #endif
        let t = UTType(filenameExtension: (e.name as NSString).pathExtension)
        if let t, t.conforms(to: .image) || t.conforms(to: .audiovisualContent) || t.conforms(to: .pdf) || t.conforms(to: .archive) { show(e) } else { editHere(e) }
    }
    private func editHere(_ e: FileEntry) {
        guard let r = pane.remote else { show(e); return }
        app.attempt { edit = try await RemoteEdit.open(e, r) }
    }
    private func show(_ e: FileEntry) {
        if pane.isLocal { preview = URL(fileURLWithPath: e.path); return }
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        app.attempt {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let file = folder.appending(path: e.name)
            guard let i = app.transfers.download(e, from: pane, to: file) else { return }
            while !i.isOver { try await Task.sleep(for: .milliseconds(100)) }
            if i.state == .done { preview = file }
        }
    }
}

#if os(macOS)
/// Opens a remote file in the user's own editor and uploads it whenever it is saved there.
@MainActor
enum OutsideEdit {
    private static var watches: [URL: Task<Void, Never>] = [:]
    static func open(_ e: FileEntry, _ pane: FilePane, _ app: AppModel) {
        guard let remote = pane.remote else { return }
        let folder = FileManager.default.temporaryDirectory.appending(path: "edit-\(UUID().uuidString)")
        let file = folder.appending(path: e.name)
        app.attempt {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            guard let i = app.transfers.download(e, from: pane, to: file) else { return }
            while !i.isOver { try await Task.sleep(for: .milliseconds(100)) }
            guard i.state == .done else { return }
            NSWorkspace.shared.open(file)
            func changed() -> Date? { (try? FileManager.default.attributesOfItem(atPath: file.path))?[.modificationDate] as? Date }
            var last = changed()
            // Editors replace files in many ways; looking at the time catches them all.
            watches[file] = Task {
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(1))
                    guard let now = changed(), now != last else { continue }
                    last = now
                    do {
                        try await remote.writeFile(path: e.path, data: Data(contentsOf: file))
                        app.report("“\(e.name)” was saved on \(pane.title).")
                    } catch { app.report(error) }
                }
            }
        }
    }
}
#endif

private struct FileInfoView: View {
    let entry: FileEntry
    let pane: FilePane
    @Environment(AppModel.self) private var app
    @State private var mode: UInt32 = 0
    @State private var recursive = false
    @State private var owner = ""
    @State private var group = ""
    @State private var space: DiskSpace?
    var body: some View {
        Editor(title: entry.name, height: 560, action: save) {
            Section {
                LabeledContent("Folder", value: (entry.path as NSString).deletingLastPathComponent)
                if !entry.isFolder { LabeledContent("Size", value: "\(entry.size.bytes) (\(entry.size) bytes)") }
                if let m = entry.modified { LabeledContent("Changed", value: Date(timeIntervalSince1970: Double(m)).formatted()) }
                if let s = space { LabeledContent("Free on this disk", value: "\(s.available.bytes) of \(s.total.bytes)") }
            }
            if entry.mode != nil {
                Section("Permissions") {
                    Grid(horizontalSpacing: 24) {
                        GridRow { Text(""); Text("Read"); Text("Write"); Text("Execute") }.font(.caption).foregroundStyle(.secondary)
                        ForEach(0..<3, id: \.self) { who in
                            GridRow { Text(["Owner", "Group", "Others"][who]); ForEach(0..<3, id: \.self) { what in Toggle("", isOn: bit(8 - who * 3 - what)).labelsHidden() } }
                        }
                    }
                    FormField("Number", text: Binding { String(mode & 0o7777, radix: 8) } set: { if let m = UInt32($0, radix: 8), m <= 0o7777 { mode = m } })
                    if entry.kind == .directory, !pane.isLocal { Toggle("Also everything inside", isOn: $recursive) }
                }
            }
            if !pane.isLocal, entry.uid != nil { Section("Owner") { FormField("User number", text: $owner).numberKeys(); FormField("Group number", text: $group).numberKeys() } }
        }
        .onAppear { (mode, owner, group) = ((entry.mode ?? 0) & 0o7777, entry.uid.map(String.init) ?? "", entry.gid.map(String.init) ?? "") }
        .task { space = try? await pane.remote?.diskSpace(path: entry.path) }
    }
    private func bit(_ n: Int) -> Binding<Bool> { .init { mode & (1 << n) != 0 } set: { if $0 { mode |= 1 << n } else { mode &= ~(1 << n) } } }
    private func save() -> Bool {
        if entry.mode != nil, mode != (entry.mode ?? 0) & 0o7777 || recursive { pane.setMode([entry], mode, recursive: recursive) }
        if let u = UInt32(owner), let g = UInt32(group), u != entry.uid || g != entry.gid { pane.change { p in try await p.remote?.setOwner(path: entry.path, uid: u, gid: g) } }
        return true
    }
}

private struct FileEditor: View {
    @Bindable var edit: RemoteEdit
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var conflict = false
    @State private var asks = false
    var body: some View {
        SheetFrame(
            title: edit.entry.name + (edit.isChanged ? " •" : ""),
            close: .init(title: "Close") { if edit.isChanged { asks = true } else { dismiss() } },
            confirm: .init(title: edit.saving ? "Saving…" : "Save", isEnabled: edit.isChanged && !edit.saving, key: .init("s")) { save(false) }
        ) { TextEditor(text: $edit.text).font(.body.monospaced()).plainTyping().padding(.horizontal, 12) }
        #if os(macOS)
        .frame(minWidth: 720, idealWidth: 900, minHeight: 480, idealHeight: 680)
        #endif
        .interactiveDismissDisabled(edit.isChanged)
        .confirmationDialog("Close without saving?", isPresented: $asks) { Button("Discard Changes", role: .destructive) { dismiss() } }
        .alert("The file changed on the server", isPresented: $conflict) { Button("Overwrite", role: .destructive) { save(true) }; Button("Cancel", role: .cancel) {} } message: { Text("Somebody else saved it since you opened it.") }
    }
    private func save(_ force: Bool) { app.attempt { if try await !edit.save(force: force) { conflict = true } } }
}

struct TransfersBar: View {
    @Environment(AppModel.self) private var app
    @State private var open = false
    var body: some View {
        let q = app.transfers!
        if !q.items.isEmpty {
            VStack(spacing: 0) {
                Divider()
                if let i = q.items.first(where: { $0.question != nil }), let c = i.question { ConflictRow(item: i, info: c); Divider() }
                HStack {
                    Button { open.toggle() } label: { Image(systemName: open ? "chevron.down" : "chevron.up") }.buttonStyle(.plain).accessibilityLabel("Transfers")
                    Text(q.active.isEmpty ? "Transfers finished" : q.active.count == 1 ? "Copying “\(q.active[0].name)”" : "Copying \(q.active.count) items").lineLimit(1)
                    if !q.active.isEmpty { if let f = q.fraction { ProgressView(value: min(f, 1)).frame(maxWidth: 220) } else { ProgressView().controlSize(.small) } }
                    Spacer()
                    if q.active.isEmpty || open { Button("Clear") { q.clearFinished() }.controlSize(.small) }
                }
                .font(.callout).padding(.horizontal, 14).padding(.vertical, 7)
                if open { ScrollView { LazyVStack(spacing: 0) { ForEach(q.items.reversed()) { TransferRow(item: $0) } } }.frame(maxHeight: 220) }
            }
            .background(.bar)
        }
    }
}
private struct ConflictRow: View {
    let item: TransferItem
    let info: ConflictInfo
    @Environment(AppModel.self) private var app
    @State private var all = false
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("“\((info.path as NSString).lastPathComponent)” is already there").bold()
            Text("New: \(info.sourceSize.bytes)\(when(info.sourceModified)) · There: \(info.existingSize.bytes)\(when(info.existingModified))").font(.caption).foregroundStyle(.secondary)
            Flow {
                Button("Replace") { go(.overwrite) }; Button("Replace if Newer") { go(.ifNewer) }; Button("Keep Both") { go(.keepBoth) }; Button("Skip") { go(.skip) }
                Toggle("For all", isOn: $all).fixedSize()
            }
        }
        .padding(12).frame(maxWidth: .infinity, alignment: .leading)
    }
    private func when(_ t: UInt32?) -> String { t.map { ", " + Date(timeIntervalSince1970: Double($0)).formatted(date: .abbreviated, time: .shortened) } ?? "" }
    private func go(_ c: Conflict) { app.transfers.answer(item, c, forAll: all) }
}
private struct TransferRow: View {
    let item: TransferItem
    @Environment(AppModel.self) private var app
    var body: some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(item.name).lineLimit(1)
                Text(detail).font(.caption).foregroundStyle(failed ? .red : .secondary).lineLimit(2)
                if !item.isOver, let f = item.fraction { ProgressView(value: min(f, 1)) }
            }
            Spacer()
            switch item.state {
            case .running: icon("pause.fill", "Pause") { app.transfers.pause(item) }; icon("xmark", "Cancel") { app.transfers.cancel(item) }
            case .paused: icon("play.fill", "Continue") { app.transfers.resume(item) }; icon("xmark", "Cancel") { app.transfers.cancel(item) }
            case .waiting: icon("xmark", "Cancel") { app.transfers.cancel(item) }
            case .failed, .cancelled: icon("arrow.clockwise", "Try Again") { app.transfers.retry(item) }
            case .done: Image(systemName: "checkmark").foregroundStyle(Look.ok)
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 6)
    }
    private var failed: Bool { if case .failed = item.state { true } else { false } }
    private func icon(_ s: String, _ l: String, _ a: @escaping () -> Void) -> some View { Button(action: a) { Image(systemName: s) }.buttonStyle(.borderless).accessibilityLabel(l) }
    private var detail: String {
        switch item.state {
        case .waiting: return "Waiting · \(item.to)"
        case .paused: return "Paused"
        case .cancelled: return "Cancelled"
        case .failed(let e): return e
        case .done: return "\(item.to)" + (item.report.map { " · \($0.files) files, \($0.bytes.bytes)" } ?? "")
        case .running:
            guard let p = item.progress else { return "Starting…" }
            let left = item.secondsLeft.map { " · " + Duration.seconds($0).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .narrow, maximumUnitCount: 2)) + " left" } ?? ""
            return "\(p.bytesDone.bytes) of \(p.bytesTotal.bytes) · \(p.speed.bytes)/s\(left)"
        }
    }
}
