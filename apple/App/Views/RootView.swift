import AppLogic
import SwiftUI
import UniformTypeIdentifiers

struct RootView: View {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @Environment(\.colorScheme) private var scheme
    @Environment(\.horizontalSizeClass) private var size
    #if os(macOS)
    @Environment(\.openSettings) private var openSettings
    @Environment(\.controlActiveState) private var active
    #endif
    @State private var workspaceName = ""
    @State private var newSnippet: SnippetEntry?
    @State private var refused = Set<String>()

    var body: some View {
        @Bindable var window = window
        Shell()
            .overlay(alignment: .top) { if window.showsPalette { PaletteView() } }
            // Above the tab bar, where there is one.
            .overlay(alignment: .bottom) { Messages().padding(.bottom, size == .compact && window.selected == nil ? 50 : 0) }
            .overlay { WindowQuestions() }
            .overlay { LockCover() }
            .accented(app.preferences)
            .chosenAppearance(app.preferences)
            .onChange(of: app.library.hosts) { SharedHosts.update(app) }
            .onChange(of: scheme, initial: true) { app.isDark = scheme == .dark }
            #if os(macOS)
            .onChange(of: active) { if active == .key { Launcher.shared.front = window } }
            .onChange(of: window.showsSettings) {
                if window.showsSettings {
                    window.showsSettings = false
                    openSettings()
                }
            }
            #else
            .sheet(isPresented: $window.showsSettings) { SettingsView().environment(app).presentationSizing() }
            #endif
            .onAppear { TerminalViews.shared.saveSnippet = { newSnippet = .init(vaultId: personal, id: "", value: Self.snippet($0)) } }
            .sheet(item: $newSnippet) { SnippetEditor(entry: $0) }
            .sheet(item: $window.snippetRequest) { SnippetRequestView(request: $0) }
            .sheet(item: $window.hostRun) { HostRunView(run: $0) }
            .sheet(item: Binding { app.sync.waiting.first { !refused.contains("\($0.id) \($0.at)") } } set: { if $0 == nil { app.sync.waiting.forEach { refused.insert("\($0.id) \($0.at)") } } }) { JoiningDevice(device: $0) }
            .sheet(isPresented: $window.showsShare) { if let s = window.session { ShareView(session: s) } }
            .sheet(isPresented: Binding { window.invitation != nil } set: { if !$0 { window.invitation = nil } }) { if let l = window.invitation { JoinVaultView(link: l) } }
            .fileImporter(isPresented: $window.showsUpload, allowedContentTypes: [.item], allowsMultipleSelection: true) { r in
                if case .success(let files) = r, let s = window.session { Self.upload(files, to: s, app) }
            }
            .alert("Save Workspace", isPresented: $window.asksWorkspaceName) {
                TextField("Name", text: $workspaceName)
                Button("Cancel", role: .cancel) {}
                Button("Save") { if !workspaceName.isEmpty { window.saveWorkspace(name: workspaceName) } }
            } message: { Text("Its terminals, their hosts, folders and arrangement can be opened again together.") }
            .onChange(of: window.asksWorkspaceName) { if window.asksWorkspaceName { workspaceName = window.terminalTab?.title ?? "" } }
            .alert("A command is still running", isPresented: Binding { window.closing != nil } set: { if !$0 { window.closing = nil } }) {
                Button("Close Anyway", role: .destructive) { window.closeAnyway() }
                Button("Cancel", role: .cancel) {}
            } message: { Text("Closing ends it.") }
            .alert("Connect to \(window.linkTarget?.address ?? "")?", isPresented: Binding { window.linkTarget != nil } set: { if !$0 { window.linkTarget = nil } }) {
                Button("Connect") { if let t = window.linkTarget { window.connect(t) } }
                Button("Cancel", role: .cancel) {}
            } message: { Text("Another app asks to open this address.") }
    }
    static func snippet(_ script: String) -> Snippet {
        var s = blankSnippet()
        s.script = script.trimmingCharacters(in: .whitespacesAndNewlines)
        s.label = String(s.script.prefix(40)).components(separatedBy: .newlines)[0]
        return s
    }
    /// Uploads files and types their paths; in a local terminal the paths are enough.
    static func upload(_ files: [URL], to s: Session, _ app: AppModel) {
        guard s.hostId != nil else { return s.paste(files.map { "'" + $0.path.replacingOccurrences(of: "'", with: "'\\''") + "'" }.joined(separator: " ") + " ") }
        app.attempt {
            for f in files {
                let opened = f.startAccessingSecurityScopedResource()
                defer { if opened { f.stopAccessingSecurityScopedResource() } }
                try await s.upload(f)
            }
        }
    }
}

struct TabDrag: Codable, Transferable {
    var tab: UUID?
    var pane: UUID?
    static var transferRepresentation: some TransferRepresentation { CodableRepresentation(contentType: .appTab) }
}
extension UTType { static let appTab = UTType(exportedAs: "app.internal.tab") }

/// The open terminals and files, in the order the user gave them. The system has no tabs that can be dragged into
/// another window or beside a pane.
struct TabStrip: View {
    @Environment(WindowModel.self) private var window
    var body: some View {
        HStack(spacing: 6) {
            ScrollViewReader { reader in
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 4) { ForEach(window.tabs) { TabItem(tab: $0).id($0.id) } }.fixedSize()
                }
                .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
                .onChange(of: window.selected, initial: true) { if let s = window.selected { withAnimation { reader.scrollTo(s) } } }
            }
            NewTabButton().labelStyle(.iconOnly).buttonStyle(.borderless)
        }
        .padding(.horizontal, 14).padding(.bottom, 9).frame(maxWidth: .infinity, alignment: .leading).background(Look.panel).overlay(alignment: .bottom) { Look.line.frame(height: 1) }
        .dropDestination(for: TabDrag.self) { list, _ in
            if let id = list.first?.tab { drop(id) }
            return true
        }
    }
    private func drop(_ id: UUID) { if window.tabs.contains(where: { $0.id == id }) { window.moveTab(id, before: nil) } else { window.take(id) } }
}

struct NewTabButton: View {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    var body: some View {
        Button("New Tab", systemImage: "plus") { window.showsPalette = true }.contextMenu {
            if app.hasLocalTerminal { Button("Local Terminal", systemImage: "terminal") { window.open(.local) } }
            Button("Files (SFTP)", systemImage: "folder") { window.openFiles(host: nil) }
            Section("Recent") {
                ForEach(app.library.recent.prefix(8), id: \.hostId) { r in
                    if let h = app.library.host(r.hostId) { Button(h.value.title) { window.openHost(h.id) } }
                }
            }
        }
        .help("New tab").accessibilityIdentifier("new-tab")
    }
}

private struct TabMark: View {
    let tab: Tab
    let on: Bool
    var body: some View {
        if let t = tab.terminal {
            if t.pinned { Image(systemName: "pin.fill").font(.caption2) }
            if t.broadcast { Image(systemName: "dot.radiowaves.left.and.right").foregroundStyle(Look.warn) }
            Dot(dot: on && t.dot == .unread ? .none : t.dot)
        }
    }
}
private struct TabPicture: View {
    let tab: Tab
    let size: Double
    @Environment(AppModel.self) private var app
    var body: some View {
        if let t = tab.terminal {
            let color = app.color(of: t)
            if let h = t.session.hostId.flatMap({ app.library.host($0) }) { HostIcon(host: h.value, size: size, color: color) } else { Badge(color: color ?? "#5D6480", size: size) { Image(systemName: "terminal") } }
        } else { Image(systemName: tab.symbol).foregroundStyle(.secondary).frame(width: size) }
    }
}
private struct CloseTab: View {
    let tab: Tab
    @Environment(WindowModel.self) private var window
    var body: some View {
        Button { window.closeTab(tab.id) } label: { Image(systemName: "xmark").font(.system(size: 9, weight: .bold)).frame(width: 20, height: 20).contentShape(.rect) }
            .buttonStyle(.plain).foregroundStyle(.secondary).accessibilityLabel("Close tab")
    }
}

struct TabRow: View {
    let tab: Tab
    var closes = true
    @Environment(WindowModel.self) private var window
    var body: some View {
        HStack(spacing: 8) {
            TabPicture(tab: tab, size: 24)
            VStack(alignment: .leading, spacing: 1) {
                Text(tab.title.isEmpty ? "Terminal" : tab.title).lineLimit(1)
                if !closes, let t = tab.terminal, !t.session.windowTitle.isEmpty { Text(t.session.windowTitle).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if tab.terminal != nil { TabMark(tab: tab, on: window.selected == tab.id) }
            if closes { CloseTab(tab: tab) }
        }
        .contentShape(.rect).modifier(TabActions(tab: tab))
    }
}

private struct TabItem: View {
    let tab: Tab
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var over = false
    var body: some View {
        let on = window.selected == tab.id
        let color = tab.terminal.flatMap { app.color(of: $0) }.map { Color(hex: $0) }
        HStack(spacing: 8) {
            TabPicture(tab: tab, size: tabHeight - 12)
            TabMark(tab: tab, on: on)
            Text(tab.title.isEmpty ? "Terminal" : tab.title).lineLimit(1).frame(maxWidth: 180, alignment: .leading)
            CloseTab(tab: tab).opacity(on || over ? 1 : 0.4)
        }
        .font(.callout).padding(.leading, 7).padding(.trailing, 9).frame(height: tabHeight)
        .foregroundStyle(on ? .primary : .secondary)
        .background(color.map { AnyShapeStyle($0.opacity(on ? 0.3 : over ? 0.18 : 0.09)) } ?? (on ? AnyShapeStyle(Look.hover) : over ? AnyShapeStyle(Look.raised) : AnyShapeStyle(.clear)), in: .rect(cornerRadius: 7))
        .contentShape(.rect).onTapGesture { window.select(tab.id) }.onHover { over = $0 }
        .modifier(TabActions(tab: tab))
        .actsAsButton { window.select(tab.id) }.accessibilityAddTraits(on ? .isSelected : [])
    }
}
#if os(macOS)
private let tabHeight = 34.0
#else
private let tabHeight = 36.0
#endif

private struct TabActions: ViewModifier {
    let tab: Tab
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var renames = false
    @State private var name = ""
    func body(content: Content) -> some View {
        content
            .draggable(TabDrag(tab: tab.id))
            .dropDestination(for: TabDrag.self) { list, _ in
                guard let id = list.first?.tab else { return false }
                if !window.tabs.contains(where: { $0.id == id }) { window.take(id) }
                window.moveTab(id, before: tab.id)
                return true
            }
            .contextMenu { menu }
            .alert("Rename Tab", isPresented: $renames) {
                TextField("Name", text: $name)
                Button("OK") { tab.terminal?.name = name }
                Button("Cancel", role: .cancel) {}
            }
    }
    @ViewBuilder private var menu: some View {
        if let t = tab.terminal {
            Button("Rename…", systemImage: "pencil") { name = t.title; renames = true }
            Button(t.pinned ? "Unpin" : "Pin", systemImage: t.pinned ? "pin.slash" : "pin") { t.pinned.toggle() }
            Menu("Colour", systemImage: "paintpalette") {
                Button("Automatic") { t.color = nil }
                ForEach(colorChoices, id: \.0) { n, c in Button(n) { t.color = c } }
            }
            if !t.session.isWatched { Button("Duplicate", systemImage: "plus.square.on.square") { window.open(t.session.source, start: .init(directory: t.session.directory), name: t.session.name) } }
            if t.sessions.count > 1 { Button("Make Panes Equal", systemImage: "rectangle.split.2x1") { t.balance() } }
            Divider()
        }
        if app.windows.count > 1 {
            Menu("Move to Window", systemImage: "macwindow") {
                ForEach(app.windows.filter { $0 !== window }) { w in Button(w.tab?.title ?? "Home") { w.take(tab.id) } }
            }
        }
        Button("Close", systemImage: "xmark") { window.closeTab(tab.id) }
        Button("Close Others") { window.closeOthers(tab.id) }
    }
}

extension View {
    /// Moves the keyboard from the terminal to this field when it appears. On the Mac the terminal
    /// holds on to it otherwise, and what is typed would go to the server.
    func takesFocus(_ focused: FocusState<Bool>.Binding) -> some View {
        onAppear {
            #if os(macOS)
            if let w = NSApp.keyWindow, w.firstResponder is TermView { w.makeFirstResponder(nil) }
            #endif
            focused.wrappedValue = true
            Task { @MainActor in
                for _ in 0..<10 where !focused.wrappedValue {
                    try? await Task.sleep(for: .milliseconds(30))
                    focused.wrappedValue = true
                }
            }
        }
    }
}

/// A line for typing that takes the keyboard when it appears, and tells of Escape and the arrows. SwiftUI's
/// own field on the iPad keeps Escape to itself.
struct KeyField: View {
    let prompt: String
    @Binding var text: String
    var large = false
    let submit: () -> Void
    let escape: () -> Void
    var move: ((Int) -> Void)?
    @FocusState private var focused: Bool
    init(_ prompt: String, text: Binding<String>, large: Bool = false, submit: @escaping () -> Void, escape: @escaping () -> Void, move: ((Int) -> Void)? = nil) {
        (self.prompt, _text, self.large, self.submit, self.escape, self.move) = (prompt, text, large, submit, escape, move)
    }
    var body: some View {
        #if os(macOS)
        TextField(prompt, text: $text).textFieldStyle(.plain).font(large ? .title3 : .body).plainTyping().focused($focused)
            .onSubmit(submit)
            .onKeyPress(.escape) { escape(); return .handled }
            .onKeyPress(.downArrow) { move?(1); return move == nil ? .ignored : .handled }
            .onKeyPress(.upArrow) { move?(-1); return move == nil ? .ignored : .handled }
            .takesFocus($focused)
        #else
        Line(field: self)
        #endif
    }
    #if os(iOS)
    private struct Line: UIViewRepresentable {
        let field: KeyField
        func makeUIView(context: Context) -> Field {
            let f = Field()
            f.font = .preferredFont(forTextStyle: field.large ? .title3 : .body)
            f.adjustsFontForContentSizeCategory = true
            (f.autocorrectionType, f.autocapitalizationType, f.spellCheckingType) = (.no, .none, .no)
            f.inlinePredictionType = .no
            f.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            f.addTarget(f, action: #selector(Field.edited), for: .editingChanged)
            f.delegate = f
            return f
        }
        func updateUIView(_ f: Field, context: Context) {
            f.field = field
            f.placeholder = field.prompt
            if f.text != field.text { f.text = field.text }
        }
        func sizeThatFits(_ p: ProposedViewSize, uiView: Field, context: Context) -> CGSize? {
            CGSize(width: p.width ?? 200, height: uiView.intrinsicContentSize.height)
        }
    }
    private final class Field: UITextField, UITextFieldDelegate {
        var field: KeyField?
        override var keyCommands: [UIKeyCommand]? {
            let keys: [(String, Selector)] = [(UIKeyCommand.inputEscape, #selector(left))]
                + (field?.move == nil ? [] : [(UIKeyCommand.inputUpArrow, #selector(up)), (UIKeyCommand.inputDownArrow, #selector(down))])
            return keys.map {
                let k = UIKeyCommand(input: $0.0, modifierFlags: [], action: $0.1)
                k.wantsPriorityOverSystemBehavior = true
                return k
            } + [UIKeyCommand(input: ".", modifierFlags: .command, action: #selector(left))]
        }
        /// Escape also comes as a plain key press.
        override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            if presses.contains(where: { $0.key?.keyCode == .keyboardEscape }) { left() } else { super.pressesBegan(presses, with: event) }
        }
        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil { Task { becomeFirstResponder() } }
        }
        @objc func edited() { field?.text = text ?? "" }
        func textFieldShouldReturn(_ f: UITextField) -> Bool {
            field?.submit()
            return false
        }
        @objc private func left() { field?.escape() }
        @objc private func up() { field?.move?(-1) }
        @objc private func down() { field?.move?(1) }
    }
    #endif
}

struct PaletteView: View {
    @Environment(WindowModel.self) private var window
    @State private var query = ""
    @State private var chosen = 0
    @State private var hovered: PaletteItem.ID?
    var body: some View {
        let items = window.palette(query)
        ZStack(alignment: .top) {
            Color.black.opacity(0.15).ignoresSafeArea().onTapGesture { close() }
            VStack(spacing: 0) {
                HStack {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                    KeyField("Host, user@address, snippet or command", text: $query, large: true, submit: { run(items) }, escape: close, move: { chosen = max(0, min(chosen + $0, items.count - 1)) })
                        .accessibilityIdentifier("palette-field")
                }
                .padding(14)
                Divider()
                ScrollViewReader { reader in
                    ScrollView {
                        LazyVStack(spacing: 1) {
                            ForEach(Array(items.enumerated()), id: \.element.id) { i, item in
                                if query.isEmpty, i == 0 || items[i - 1].group != item.group {
                                    Text(item.group.title).font(.caption).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 12).padding(.top, 8)
                                }
                                row(item, on: i == chosen).id(item.id).onHover { hovered = $0 ? item.id : hovered == item.id ? nil : hovered }.onTapGesture { chosen = i; run(items) }
                                    .actsAsButton { chosen = i; run(items) }.accessibilityAddTraits(i == chosen ? .isSelected : [])
                            }
                        }
                        .padding(6)
                    }
                    .frame(maxHeight: 420)
                    .fixedSize(horizontal: false, vertical: items.count < 8)
                    .onChange(of: chosen) { if items.indices.contains(chosen) { reader.scrollTo(items[chosen].id) } }
                }
                if items.isEmpty { Text(query.isEmpty ? "Type a name, or an address such as user@example.com" : "Nothing found").foregroundStyle(.secondary).padding(20) }
            }
            .floating(14)
            .frame(maxWidth: 620)
            .padding(.top, 60).padding(.horizontal, 20)
        }
        .onChange(of: query) { chosen = 0 }
    }
    #if os(macOS)
    private let rowHeight = 34.0
    #else
    private let rowHeight = 44.0
    #endif
    private func row(_ i: PaletteItem, on: Bool) -> some View {
        let quiet = Look.textSoft
        return HStack(spacing: 10) {
            Image(systemName: i.symbol).frame(width: 20).foregroundStyle(quiet)
            Text(i.title).lineLimit(1)
            Text(i.detail).font(.callout).foregroundStyle(quiet).lineLimit(1)
            Spacer()
            if let s = i.shortcut { Text(s).font(.callout).foregroundStyle(quiet) }
        }
        .padding(.horizontal, 10).frame(height: rowHeight)
        .background(on ? AnyShapeStyle(Look.hover) : hovered == i.id ? AnyShapeStyle(Look.hover.opacity(0.5)) : AnyShapeStyle(.clear), in: .rect(cornerRadius: 8))
        .foregroundStyle(Look.text)
        .contentShape(.rect)
    }
    private func run(_ items: [PaletteItem]) {
        guard items.indices.contains(chosen) else { return }
        window.showsPalette = false
        items[chosen].run(window)
    }
    private func close() {
        window.showsPalette = false
        window.focusTerminal()
    }
}

struct Messages: View {
    @Environment(AppModel.self) private var app
    var body: some View {
        VStack(spacing: 8) {
            ForEach(app.messages, id: \.id) { m in
                HStack(alignment: .firstTextBaseline) {
                    Image(systemName: "exclamationmark.bubble").foregroundStyle(.secondary)
                    Text(m.text).textSelection(.enabled)
                    Button { app.dismiss(m.id) } label: { Image(systemName: "xmark") }.buttonStyle(.plain).foregroundStyle(.secondary).accessibilityLabel("Dismiss")
                }
                .padding(14).floating()
                .task {
                    try? await Task.sleep(for: .seconds(4 + Double(m.text.count) / 15))
                    app.dismiss(m.id)
                }
            }
        }
        .frame(maxWidth: 520).padding(16).animation(.snappy, value: app.messages.map(\.id))
    }
}

private struct WindowQuestions: View {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    private let keys = SecurityKeys.shared
    var body: some View {
        @Bindable var sync = app.sync
        ZStack {
            if let q = app.prompts.question(for: nil), app.windows.first === window || Launcher.shared.front === window {
                Color.black.opacity(0.25).ignoresSafeArea()
                QuestionCard(question: q).id(q.id)
            }
            if let s = keys.stage { SecurityKeyCard(stage: s) }
        }
        .sheet(isPresented: Binding { app.sync.newRecoveryKey != nil && Launcher.shared.front === window } set: { if !$0 { app.sync.newRecoveryKey = nil } }) {
            if let k = app.sync.newRecoveryKey { RecoveryKeyView(key: k) }
        }
        .alert("Your code is \(app.account.joinCode?.code ?? "")", isPresented: Binding { app.account.joinCode != nil && Launcher.shared.front === window } set: { if !$0 { app.account.joinCode = nil } }) {
            Button("OK") {}
        } message: { Text("Tell it to the owner of the vault, in a call or in person. The vault opens here once they typed it in.") }
    }
}

private struct SecurityKeyCard: View {
    let stage: SecurityKeys.Stage
    @State private var pin = ""
    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: "key.radiowaves.forward").font(.largeTitle).foregroundStyle(.tint)
            switch stage {
            case .touch:
                Text("Touch your security key").font(.headline)
                Text("Plug it in if it is not yet there.").foregroundStyle(.secondary)
            case .pin(let wrong):
                Text(wrong ? "Wrong PIN. Try again." : "PIN of your security key").font(.headline)
                SecureField("PIN", text: $pin).textFieldStyle(.roundedBorder).frame(width: 220).onSubmit { send(pin) }
                HStack { Button("Cancel") { send(nil) }; Button("Continue") { send(pin) }.buttonStyle(.primary).disabled(pin.isEmpty) }
            }
        }
        .padding(24).floating(16)
    }
    private func send(_ p: String?) {
        SecurityKeys.shared.answer(pin: p)
        pin = ""
    }
}

struct LockCover: View {
    @Environment(AppModel.self) private var app
    @State private var pin = ""
    var body: some View {
        if app.lock.isLocked || app.lock.isCovered {
            ZStack {
                Rectangle().fill(.ultraThickMaterial).ignoresSafeArea()
                if app.lock.isLocked {
                    VStack(spacing: 18) {
                        Image(systemName: "lock.fill").font(.system(size: 44)).foregroundStyle(.tint)
                        Text("\(Product.name) is locked").font(.title2)
                        if app.lock.hasPin {
                            SecureField("PIN", text: $pin).textFieldStyle(.roundedBorder).numberKeys().frame(width: 200).multilineTextAlignment(.center).onSubmit(unlock)
                            if let w = app.lock.waitUntil, w > Date() { Text("Too many tries. Again at \(w.formatted(date: .omitted, time: .standard)).").foregroundStyle(Look.bad) } else if app.lock.wrongTries > 0 { Text("Wrong PIN").foregroundStyle(Look.bad) }
                            Button("Unlock", action: unlock).buttonStyle(.primary).disabled(pin.isEmpty)
                        }
                        if app.lock.settings.biometrics || !app.lock.hasPin { Button("Unlock with Touch ID, Face ID or Passcode") { Task { await app.lock.unlockWithBiometrics() } } }
                    }
                    .task { await app.lock.unlockWithBiometrics() }
                }
            }
        }
    }
    private func unlock() {
        _ = app.lock.unlock(pin: pin)
        pin = ""
    }
}

extension View {
    @ViewBuilder func presentationSizing() -> some View {
        #if os(iOS)
        presentationSizing(.page)
        #else
        self
        #endif
    }
}
