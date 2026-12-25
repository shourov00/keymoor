import AppLogic
import SwiftUI
import UniformTypeIdentifiers

struct SettingsView: View {
    enum Page: String, CaseIterable, Identifiable {
        case look = "Appearance", terminal = "Terminal", themes = "Themes", keyboard = "Keyboard", shortcuts = "Shortcuts", highlight = "Highlighting"
        case files = "Files", logs = "Logs", security = "Security", devices = "Devices", sync = "Sync and Backup", account = "Account", vaults = "Shared Vaults", assistant = "Assistant", about = "About"
        var id: String { rawValue }
        var symbol: String {
            switch self {
            case .look: "paintbrush"
            case .terminal: "terminal"
            case .themes: "paintpalette"
            case .keyboard: "keyboard"
            case .shortcuts: "command"
            case .highlight: "highlighter"
            case .files: "folder"
            case .logs: HomeSection.logs.symbol
            case .security: "lock"
            case .devices: "laptopcomputer.and.iphone"
            case .sync: "arrow.triangle.2.circlepath"
            case .account: "person.crop.circle"
            case .vaults: "person.2"
            case .assistant: "sparkles"
            case .about: "info.circle"
            }
        }
    }
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    #if os(iOS)
    // On a phone the list comes first.
    @State private var page: Page? = UIDevice.current.userInterfaceIdiom == .phone ? nil : .look
    #else
    @State private var page: Page? = .look
    #endif
    #if os(iOS)
    private var isPhone: Bool { UIDevice.current.userInterfaceIdiom == .phone }
    #else
    private func step(_ d: MoveCommandDirection) {
        if let i = pages.firstIndex(of: page ?? .look), let next = pages[safe: d == .down ? i + 1 : d == .up ? i - 1 : -1] { page = next }
    }
    #endif
    private var pages: [Page] { Page.allCases.filter { app.account.isConfigured || $0 != .account && $0 != .vaults } }
    var body: some View {
        columns.overlay(alignment: .bottom) { Messages() }
    }
    private var columns: some View {
        NavigationSplitView {
            #if os(macOS)
            ScrollView {
                VStack(spacing: 2) { ForEach(pages) { p in SideRow(isOn: page == p) { page = p } content: { SideLabel(title: p.rawValue, symbol: p.symbol) }.accessibilityIdentifier("settings-\(p.rawValue)") } }.padding(10)
            }
            .focusable().focusEffectDisabled().onMoveCommand(perform: step)
            .background(Look.window, ignoresSafeAreaEdges: .all)
            .frame(minWidth: 204).navigationSplitViewColumnWidth(min: 204, ideal: 210, max: 240)
            .toolbar(removing: .sidebarToggle)
            #else
            List(pages, selection: $page) { p in Label { Text(p.rawValue) } icon: { Image(systemName: p.symbol).foregroundStyle(p == page && !isPhone ? AnyShapeStyle(.primary) : AnyShapeStyle(Look.textSoft)) }.tag(p).accessibilityIdentifier("settings-\(p.rawValue)") }
                .scrollContentBackground(isPhone ? .automatic : .hidden).background(isPhone ? .clear : Look.window, ignoresSafeAreaEdges: .all)
                .navigationSplitViewColumnWidth(230)
                .navigationTitle("Settings")
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
            #endif
        } detail: {
            NavigationStack { GroupedForm { content }.formButtons().navigationTitle(page?.rawValue ?? "").toolbarTitleDisplayMode(.inline) }
        }
        // The key shows in a sheet of the window, which waits until this one is gone.
        .onChange(of: app.sync.newRecoveryKey != nil) { if $1 { dismiss() } }
    }
    @ViewBuilder private var content: some View {
        switch page {
        case .look, nil: LookSettings()
        case .terminal: TerminalSettings()
        case .themes: ThemeSettings()
        case .keyboard: KeyboardSettings()
        case .shortcuts: ShortcutSettings()
        case .highlight: HighlightSettings()
        case .files: FileSettings()
        case .logs: LogSettings()
        case .security: SecuritySettings()
        case .devices: DeviceSettings()
        case .sync: SyncSettings()
        case .account: AccountSettings()
        case .vaults: VaultSettings()
        case .assistant: AssistantSettings()
        case .about: AboutSettings()
        }
    }
}

private struct LookSettings: View {
    @Environment(AppModel.self) private var app
    var body: some View {
        @Bindable var app = app
        Section {
            Picker("Appearance", selection: $app.preferences.appearance) { Text("Like the System").tag(Appearance.system); Text("Light").tag(Appearance.light); Text("Dark").tag(Appearance.dark) }
            LabeledContent("Accent colour") {
                HStack {
                    ForEach([("Standard", "")] + colorChoices, id: \.0) { n, c in Button { app.preferences.accent = c } label: { Circle().fill(c.isEmpty ? Look.accent : Color(hex: c)).frame(width: 20, height: 20).overlay { if app.preferences.accent == c { Circle().strokeBorder(.primary, lineWidth: 2) } } }.buttonStyle(.plain).accessibilityLabel(n) }
                    ColorPicker("Other", selection: Binding { app.preferences.accent.isEmpty ? Look.accent : Color(hex: app.preferences.accent) } set: { app.preferences.accent = $0.hex }, supportsOpacity: false).labelsHidden()
                }
            }
            Picker("Tabs", selection: $app.preferences.tabs) { Text("At the Top").tag(TabPlacement.top); Text("At the Side").tag(TabPlacement.side) }
            Toggle("A colour for each terminal", isOn: $app.preferences.colorTabs)
        }
        Section("Host List") {
            Picker("Layout", selection: $app.preferences.hostLayout) { Text("Grid").tag(HostLayout.grid); Text("List").tag(HostLayout.list) }
            Picker("Order", selection: $app.preferences.hostSort) { Text("My Order").tag(HostSort.custom); Text("Name").tag(HostSort.name); Text("Last Used").tag(HostSort.recent) }
            Toggle("Show tags", isOn: $app.preferences.showTags)
            Toggle("Compact", isOn: $app.preferences.compact)
        }
        Section("Show in the Sidebar") {
            ForEach(HomeSection.allCases.filter { $0 != .hosts }) { s in
                Toggle(s.title, isOn: Binding { !app.preferences.hiddenSections.contains(s.rawValue) } set: { if $0 { app.preferences.hiddenSections.removeAll { $0 == s.rawValue } } else { app.preferences.hiddenSections.append(s.rawValue) } })
            }
        }
        Section("Windows and Tabs") {
            Toggle("Open the tabs of the last time", isOn: $app.preferences.restoreTabs)
            Toggle("Ask before closing a running command", isOn: $app.preferences.confirmClose)
        }
    }
}

private struct TerminalSettings: View {
    @Environment(AppModel.self) private var app
    @State private var picksFont = false
    var body: some View {
        @Bindable var app = app
        Section { ThemeSample(theme: app.defaultTheme, font: app.preferences.fontName, size: app.preferences.fontSize) }
        Section("Text") {
            Picker("Font", selection: $app.preferences.fontName) { Text("System Monospaced").tag(""); ForEach(Fonts.shared.names, id: \.self) { Text($0).tag($0) } }
            Button("Add Font File…") { picksFont = true }
            Stepper("Size: \(app.preferences.fontSize.formatted())", value: $app.preferences.fontSize, in: 6...48)
            Stepper("Margin: \(Int(app.preferences.padding))", value: $app.preferences.padding, in: 0...40, step: 2)
            Toggle("Bold text in bright colours", isOn: $app.preferences.brightBold)
            Picker("Minimum contrast", selection: $app.preferences.minimumContrast) { Text("As the theme has it").tag(1.0); Text("3 : 1").tag(3.0); Text("4.5 : 1").tag(4.5); Text("7 : 1").tag(7.0) }
        }
        Section("Cursor") {
            Picker("Shape", selection: $app.preferences.cursor) { Text("Block").tag(CursorStyle.block); Text("Bar").tag(CursorStyle.bar); Text("Underline").tag(CursorStyle.underline) }
            Toggle("Blinks", isOn: $app.preferences.cursorBlinks)
        }
        Section("Window") {
            #if os(macOS)
            LabeledContent("Background opacity") { Slider(value: $app.preferences.opacity, in: 0.4...1) }
            #endif
            Picker("Lines to keep", selection: $app.preferences.lineLimit) { ForEach([1_000, 5_000, 10_000, 50_000, 200_000], id: \.self) { Text($0.formatted()).tag($0) } }
        }
        Section("Bell and Notifications") {
            Picker("Bell", selection: $app.preferences.bell) { Text("Nothing").tag(BellChoice.none); Text("Sound").tag(BellChoice.sound); Text("Flash").tag(BellChoice.flash); Text("Both").tag(BellChoice.both) }
            Toggle("Notify when a terminal in the background rings", isOn: $app.preferences.bellNotifies)
            Toggle("Notify when a long command is done", isOn: $app.preferences.notifyWhenDone)
        }
        Section("Clipboard") {
            Toggle("Copy what is selected", isOn: $app.preferences.copyOnSelect)
            #if os(macOS)
            Toggle("Right click pastes", isOn: $app.preferences.rightClickPastes)
            #endif
            Toggle("Ask before pasting several lines", isOn: $app.preferences.confirmMultilinePaste)
            Toggle("Programs on servers may fill the clipboard (OSC 52)", isOn: $app.preferences.remoteClipboard)
        }
        .fileImporter(isPresented: $picksFont, allowedContentTypes: [.font]) { if case .success(let u) = $0 { app.attempt { try Fonts.shared.add(u) } } }
    }
}

struct ThemeSample: View {
    let theme: ThemeColors
    var font = ""
    var size = 12.0
    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            (part("deploy", 10) + part("@", 7) + part("web-1", 14) + part(" ~/site ", 12) + part("$ ls -l", nil))
            (part("drwxr-xr-x ", nil) + part("assets", 12) + part("  -rwxr-xr-x ", nil) + part("build.sh", 10))
            (part("error: ", 9) + part("2 checks failed ", nil) + part("warning ", 11) + part("skipped", 13))
            HStack(spacing: 3) { ForEach(Array(theme.ansi.prefix(16).enumerated()), id: \.offset) { Rectangle().fill(Color(hex: $1)).frame(height: 8) } }
        }
        .font(SwiftUI.Font(Fonts.font(font, size: size))).lineLimit(1).padding(10).frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(hex: theme.background), in: .rect(cornerRadius: 8))
        .accessibilityLabel("Sample of the theme \(theme.name)")
    }
    private func part(_ t: String, _ c: Int?) -> Text { Text(t).foregroundColor(Color(hex: c.flatMap { theme.ansi[safe: $0] } ?? theme.foreground)) }
}

private struct ThemeSettings: View {
    @Environment(AppModel.self) private var app
    @State private var edited: ThemeEntry?
    @State private var picks = false
    @State private var search = ""
    var body: some View {
        @Bindable var app = app
        Section {
            Toggle("Another theme in light mode", isOn: $app.preferences.themeFollowsSystem)
            TextField("Search", text: $search).plainTyping()
            HStack { Button("New Theme…") { new(app.defaultTheme) }; Button("Import…") { picks = true } }.buttonStyle(.bordered)
        } footer: { Hint("Imports themes of iTerm2 (.itermcolors), Windows Terminal, Ghostty and kitty. Hosts and groups can have their own theme.") }
        let list = app.library.themes.map { ($0.id, ThemeColors($0.value), ThemeEntry?.some($0)) } + app.builtin.map { ($0.name, $0, nil) }
        Section {
            LazyVGrid(columns: [.init(.adaptive(minimum: 230))], spacing: 12) {
                ForEach(list.filter { search.isEmpty || $0.1.name.localizedCaseInsensitiveContains(search) }, id: \.0) { id, t, own in
                    VStack(alignment: .leading) {
                        ThemeSample(theme: t, size: 10)
                        HStack { Text(t.name).font(.callout).lineLimit(1); if isUsed(id, t) { Image(systemName: "checkmark.circle.fill").foregroundStyle(.tint) } }
                    }
                    .onTapGesture { use(id, light: app.preferences.themeFollowsSystem && !t.isDark) }
                    .actsAsButton { use(id, light: app.preferences.themeFollowsSystem && !t.isDark) }
                    .contextMenu {
                        Button("Use") { use(id, light: false) }
                        if app.preferences.themeFollowsSystem { Button("Use in Light Mode") { use(id, light: true) } }
                        Button("Copy and Change…") { new(t) }
                        if let own { Button("Change…") { edited = own }; Button("Delete", role: .destructive) { app.change([.theme]) { try app.core.delete(vaultId: own.vaultId, id: own.id, withContents: false) } } }
                    }
                }
            }
        }
        .sheet(item: $edited) { ThemeEditor(entry: $0) }
        .fileImporter(isPresented: $picks, allowedContentTypes: [.item], allowsMultipleSelection: true) { r in
            guard case .success(let l) = r else { return }
            for u in l {
                app.attempt {
                    let name = u.deletingPathExtension().lastPathComponent
                    guard let t = parseTheme(name: name, text: String(decoding: try u.contents(), as: UTF8.self)) else { throw CoreError.Failed(message: "“\(u.lastPathComponent)” holds no colours") }
                    _ = try app.core.saveTheme(vaultId: personal, id: nil, value: .init(t))
                    app.library.refresh([.theme])
                }
            }
        }
    }
    private func new(_ t: ThemeColors) { var v = TerminalTheme(t); v.name += " copy"; edited = .init(vaultId: personal, id: "", value: v) }
    private func isUsed(_ id: String, _ t: ThemeColors) -> Bool { app.defaultTheme == t || app.preferences.themeFollowsSystem && [app.preferences.lightTheme, app.preferences.darkTheme].contains(id) }
    private func use(_ id: String, light: Bool) { if light { app.preferences.lightTheme = id } else { app.preferences.darkTheme = id } }
}
private struct ThemeEditor: View {
    @State var entry: ThemeEntry
    @Environment(AppModel.self) private var app
    private static let names = ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"]
    var body: some View {
        Editor(title: "Theme", canSave: !entry.value.name.isEmpty, width: 600, height: 700, action: {
            app.attempt { _ = try app.core.saveTheme(vaultId: entry.vaultId, id: entry.id.isEmpty ? nil : entry.id, value: entry.value) } != nil
        }) {
            Section { ThemeSample(theme: .init(entry.value)); FormField("Name", text: $entry.value.name); Toggle("Dark theme", isOn: $entry.value.isDark) }
            Section {
                color("Text", $entry.value.foreground); color("Background", $entry.value.background); color("Cursor", $entry.value.cursor); color("Selection", $entry.value.selection)
            } footer: {
                let c = colorContrast(a: entry.value.foreground, b: entry.value.background)
                Hint("Contrast of text and background: \(c.formatted(.number.precision(.fractionLength(1)))) : 1" + (c < 4.5 ? ". Hard to read; aim for at least 4.5." : ""))
            }
            Section("Colours") {
                ForEach(0..<8, id: \.self) { i in
                    LabeledContent(Self.names[i]) { HStack { ForEach([i, i + 8], id: \.self) { n in ColorPicker(n < 8 ? "Normal" : "Bright", selection: bind($entry.value.ansi[n]), supportsOpacity: false).labelsHidden() } } }
                }
            }
        }
    }
    private func bind(_ b: Binding<String>) -> Binding<Color> { .init { Color(hex: b.wrappedValue) } set: { b.wrappedValue = $0.hex } }
    private func color(_ t: String, _ b: Binding<String>) -> some View { ColorPicker(t, selection: bind(b), supportsOpacity: false) }
}

private struct KeyboardSettings: View {
    @Environment(AppModel.self) private var app
    @State private var edited: BarGroup?
    var body: some View {
        @Bindable var app = app
        Section("Autocomplete") {
            Toggle("Suggest commands, options and files", isOn: $app.preferences.suggestions)
            Toggle("While typing", isOn: $app.preferences.suggestWhileTyping).disabled(!app.preferences.suggestions)
            Toggle("Remember commands", isOn: $app.preferences.keepHistory)
        }
        Section("Keys") {
            Toggle("Option works as Meta", isOn: $app.preferences.optionIsMeta)
            Toggle("Backspace sends Control-H", isOn: $app.preferences.backspaceSendsH)
        }
        #if os(iOS)
        Section("Touch") {
            Picker("Swiping sideways", selection: $app.preferences.swipe) { Text("Does nothing").tag(SwipeAction.none); Text("Moves the cursor").tag(SwipeAction.arrows); Text("Changes the tab").tag(SwipeAction.switchTab) }
            Picker("Tapping twice", selection: $app.preferences.doubleTap) { Text("Selects a word").tag(DoubleTapAction.selectWord); Text("Presses Tab").tag(DoubleTapAction.tab) }
            Toggle("Hold and drag for the arrow keys", isOn: $app.preferences.holdForArrows)
        }
        #endif
        Section {
            List {
                ForEach($app.preferences.bar) { $g in
                    HStack {
                        Toggle(g.title, isOn: Binding { !g.hidden } set: { g.hidden = !$0 }).labelsHidden()
                        VStack(alignment: .leading) { Text(g.title); Text(g.keys.map(\.label).joined(separator: "  ")).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
                        Spacer()
                        Button("Edit…") { edited = g }.buttonStyle(.borderless)
                    }
                }
                .onMove { app.preferences.bar.move(fromOffsets: $0, toOffset: $1) }
                .onDelete { app.preferences.bar.remove(atOffsets: $0) }
            }
            Button("Add Group…") { edited = .init(title: "", keys: []) }
            Button("Standard Keys") { app.preferences.bar = BarGroup.standard }
        } header: { Text("Bar Above the Keyboard") } footer: { Hint("Drag to change the order.") }
        .sheet(item: $edited) { BarEditor(group: $0) }
    }
}
private struct BarEditor: View {
    @State var group: BarGroup
    @Environment(AppModel.self) private var app
    @State private var text = ""
    private var known: [BarKey] {
        [.escape, .tab, .control, .option, .enter, .left, .right, .up, .down, .home, .end, .pageUp, .pageDown, .insert, .delete, .paste, .password, .snippets, .history, .assistant, .upload, .hideKeyboard]
            + (1...12).map(BarKey.function) + "abcdefghijklmnopqrstuvwxyz".map { .controlLetter(String($0)) }
    }
    var body: some View {
        Editor(title: "Keys", canSave: !group.title.isEmpty && !group.keys.isEmpty, action: {
            if let i = app.preferences.bar.firstIndex(where: { $0.id == group.id }) { app.preferences.bar[i] = group } else { app.preferences.bar.append(group) }
            return true
        }) {
            FormField("Name", text: $group.title)
            Section("Keys in This Group") {
                List { ForEach(Array(group.keys.enumerated()), id: \.offset) { i, k in HStack { Text(k.label); Spacer(); Button { group.keys.remove(at: i) } label: { Image(systemName: "minus.circle") }.buttonStyle(.borderless).accessibilityLabel("Remove") } }.onMove { group.keys.move(fromOffsets: $0, toOffset: $1) } }
                HStack { TextField("Characters or text to type", text: $text).plainTyping(); Button("Add") { group.keys.append(.text(text)); text = "" }.disabled(text.isEmpty) }
            }
            Section("Add") { Flow { ForEach(known.filter { !group.keys.contains($0) }, id: \.self) { k in Button(k.label) { group.keys.append(k) }.buttonStyle(.bordered).controlSize(.small) } } }
        }
    }
}

private struct ShortcutSettings: View {
    @Environment(AppModel.self) private var app
    @State private var recording: AppCommand?
    @State private var note = ""
    @State private var search = ""
    var body: some View {
        @Bindable var app = app
        Section {
            Picker("Set", selection: $app.preferences.shortcuts.preset) { ForEach(Shortcuts.Preset.allCases, id: \.self) { Text($0.title).tag($0) } }
            TextField("Search", text: $search).plainTyping()
            if !app.preferences.shortcuts.changes.isEmpty { Button("Undo All My Changes") { app.preferences.shortcuts.changes = [:] } }
            if !note.isEmpty { Text(note).foregroundStyle(Look.warn) }
        }
        Section {
            ForEach(AppCommand.allCases.filter { search.isEmpty || $0.title.localizedCaseInsensitiveContains(search) }) { c in
                HStack {
                    Text(c.title)
                    Spacer()
                    if recording == c { KeyRecorder { take($0, c) }.frame(width: 150, height: 26) } else {
                        Button(app.preferences.shortcuts[c]?.display ?? "None") { recording = c; note = "" }.buttonStyle(.bordered)
                        Button { app.preferences.shortcuts.set(nil, for: c) } label: { Image(systemName: "xmark.circle") }.buttonStyle(.borderless).disabled(app.preferences.shortcuts[c] == nil).accessibilityLabel("No shortcut")
                    }
                }
            }
        }
    }
    private func take(_ k: KeyCombo?, _ c: AppCommand) {
        recording = nil
        guard let k else { return }
        guard k.isSafe else { note = "Use ⌘, ⌃⌥ or ⌃⇧. Other keys belong to the programs in the terminal."; return }
        if let other = app.preferences.shortcuts.set(k, for: c) { note = "“\(other.title)” has no shortcut any more." }
    }
}
struct KeyRecorder {
    let done: (KeyCombo?) -> Void
    final class Field: PlatformView {
        var done: ((KeyCombo?) -> Void)?
        #if os(macOS)
        private var monitor: Any?
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = window == nil ? nil : NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] e in
                guard let self, let done = self.done else { return e }
                let f = e.modifierFlags
                var m: KeyCombo.Modifiers = []
                if f.contains(.command) { m.insert(.command) }
                if f.contains(.shift) { m.insert(.shift) }
                if f.contains(.option) { m.insert(.option) }
                if f.contains(.control) { m.insert(.control) }
                let named = [123: "left", 124: "right", 125: "down", 126: "up", 36: "return", 48: "tab", 53: "escape", 49: "space", 51: "delete"][Int(e.keyCode)]
                let key = named ?? e.characters(byApplyingModifiers: [])?.lowercased() ?? ""
                self.done = nil
                done(key.isEmpty || key == "escape" && m.isEmpty ? nil : KeyCombo(key, m))
                return nil
            }
        }
        #else
        override var canBecomeFirstResponder: Bool { true }
        override func didMoveToWindow() { super.didMoveToWindow(); if window != nil { DispatchQueue.main.async { self.becomeFirstResponder() } } }
        override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            guard let k = presses.first?.key, let done, k.keyCode.rawValue < 0xE0 else { return super.pressesBegan(presses, with: event) }
            var m: KeyCombo.Modifiers = []
            if k.modifierFlags.contains(.command) { m.insert(.command) }
            if k.modifierFlags.contains(.shift) { m.insert(.shift) }
            if k.modifierFlags.contains(.alternate) { m.insert(.option) }
            if k.modifierFlags.contains(.control) { m.insert(.control) }
            let named: String? = switch k.keyCode {
            case .keyboardLeftArrow: "left"
            case .keyboardRightArrow: "right"
            case .keyboardUpArrow: "up"
            case .keyboardDownArrow: "down"
            case .keyboardReturnOrEnter: "return"
            case .keyboardTab: "tab"
            case .keyboardEscape: "escape"
            case .keyboardSpacebar: "space"
            case .keyboardDeleteOrBackspace: "delete"
            default: nil
            }
            let key = named ?? k.charactersIgnoringModifiers.lowercased()
            self.done = nil
            done(key.isEmpty || key == "escape" && m.isEmpty ? nil : KeyCombo(key, m))
        }
        #endif
    }
    @MainActor fileprivate func make() -> Field {
        let f = Field()
        f.done = done
        #if os(macOS)
        let l = NSTextField(labelWithString: "Press the keys…")
        l.frame = .init(x: 0, y: 4, width: 150, height: 18)
        l.alignment = .center
        #else
        let l = UILabel(frame: .init(x: 0, y: 0, width: 150, height: 26))
        (l.text, l.textAlignment, l.textColor) = ("Press the keys…", .center, .tintColor)
        #endif
        f.addSubview(l)
        return f
    }
}
#if os(macOS)
extension KeyRecorder: NSViewRepresentable {
    func makeNSView(context: Context) -> Field { make() }
    func updateNSView(_ v: Field, context: Context) {}
}
#else
extension KeyRecorder: UIViewRepresentable {
    func makeUIView(context: Context) -> Field { make() }
    func updateUIView(_ v: Field, context: Context) {}
}
#endif

private struct HighlightSettings: View {
    @Environment(AppModel.self) private var app
    var body: some View {
        @Bindable var app = app
        Section { Toggle("Colour words in the output", isOn: $app.preferences.highlight); Button("Standard Rules") { app.preferences.highlightRules = defaultHighlightRules() } } footer: { Hint("Regular expressions. Text that already has a colour keeps it.") }
        Section("Rules") {
            ForEach(app.preferences.highlightRules.indices, id: \.self) { i in
                let r = Binding { app.preferences.highlightRules[safe: i] ?? HighlightRule(name: "", pattern: "", color: "#FFFFFF", ignoreCase: true, enabled: false) } set: { if app.preferences.highlightRules.indices.contains(i) { app.preferences.highlightRules[i] = $0 } }
                VStack(alignment: .leading) {
                    HStack {
                        Toggle("On", isOn: r.enabled).labelsHidden()
                        TextField("Name", text: r.name).labelsHidden()
                        ColorPicker("Colour", selection: Binding { shown(r.wrappedValue.color) } set: { r.wrappedValue.color = $0.hex }, supportsOpacity: false).labelsHidden()
                        Button { app.preferences.highlightRules.remove(at: i) } label: { Image(systemName: "minus.circle") }.buttonStyle(.borderless).accessibilityLabel("Remove")
                    }
                    HStack { TextField("Pattern", text: r.pattern).labelsHidden().font(.callout.monospaced()).plainTyping(); Toggle("Aa", isOn: Binding { !r.wrappedValue.ignoreCase } set: { r.wrappedValue.ignoreCase = !$0 }).toggleStyle(.button).help("Upper and lower case matter") }
                    if app.invalidRules.contains(r.wrappedValue.name) { Text("This pattern is not valid.").font(.caption).foregroundStyle(Look.bad) }
                }
                .alignmentGuide(.listRowSeparatorLeading) { _ in 0 }
            }
            Button("Add Rule") { app.preferences.highlightRules.append(.init(name: "New rule", pattern: "", color: "#E2B203", ignoreCase: true, enabled: true)) }
        }
        .disabled(!app.preferences.highlight)
    }
    /// Colours are `#RRGGBB` or the number of a colour in the theme.
    private func shown(_ c: String) -> Color { Color(hex: Int(c).flatMap { app.defaultTheme.ansi[safe: $0] } ?? c) }
}

private struct FileSettings: View {
    @Environment(AppModel.self) private var app
    var body: some View {
        @Bindable var app = app
        Section {
            Toggle("Show hidden files", isOn: $app.preferences.showHiddenFiles)
            Stepper("Copies at the same time: \(app.preferences.parallelTransfers)", value: $app.preferences.parallelTransfers, in: 1...8)
            #if os(macOS)
            Toggle("Open remote files in my own editor", isOn: $app.preferences.editorPrefersSystem)
            #endif
        }
    }
}

private struct LogSettings: View {
    @Environment(AppModel.self) private var app
    @State private var on = Set<String>()
    @State private var stopping: Vault?
    var body: some View {
        let vaults = app.library.vaults.filter { $0.state != .locked && app.library.canEdit($0.id) }
        Section {
            ForEach(vaults, id: \.id) { v in
                Toggle(vaults.count == 1 ? "Save session logs" : v.title, isOn: Binding { on.contains(v.id) } set: { if $0 { keep(v, true) } else { stopping = v } })
            }
        } header: { if vaults.count > 1 { Text("Save Session Logs In") } } footer: {
            Hint("What is on the screen of a terminal is saved by itself, encrypted like the rest of the vault. Of every host the last session is kept, and every session with a bookmark. A host can be left out in its own settings.")
        }
        .onAppear { on = Set(vaults.map(\.id).filter { app.core.keepsLogs(vaultId: $0) }) }
        .confirmationDialog("Stop saving logs?", isPresented: Binding { stopping != nil } set: { if !$0 { stopping = nil } }, presenting: stopping) { v in
            Button("Stop and Delete Logs", role: .destructive) { keep(v, false) }
        } message: { v in Text("All logs in “\(v.title)” are deleted on every device, also those with a bookmark. This cannot be undone.") }
    }
    private func keep(_ v: Vault, _ keeps: Bool) {
        app.change([.sessionLog]) { try app.core.setKeepsLogs(vaultId: v.id, on: keeps) }
        if app.core.keepsLogs(vaultId: v.id) { on.insert(v.id) } else { on.remove(v.id) }
    }
}

private struct SecuritySettings: View {
    @Environment(AppModel.self) private var app
    @State private var pin = ""
    @State private var again = ""
    @State private var asksPin = false
    @State private var widgets = SharedHosts.isOn
    #if os(macOS) && DIRECT
    @State private var agent = true
    #endif
    var body: some View {
        @Bindable var lock = app.lock!
        Section("App Lock") {
            Toggle("Lock the app", isOn: $lock.settings.enabled)
            if lock.settings.enabled {
                Toggle("Touch ID or Face ID", isOn: $lock.settings.biometrics)
                Picker("Lock", selection: $lock.settings.delay) { Text("At once").tag(0.0); Text("After 1 minute").tag(60.0); Text("After 5 minutes").tag(300.0); Text("After 15 minutes").tag(900.0); Text("After 1 hour").tag(3600.0) }
                Button(app.lock.hasPin ? "Change PIN…" : "Set a PIN…") { (pin, again) = ("", ""); asksPin = true }
                if app.lock.hasPin { Button("Remove PIN", role: .destructive) { app.lock.setPin(nil) } }
            }
        }
        .alert("New PIN", isPresented: $asksPin) {
            SecureField("PIN, at least 4 digits", text: $pin).numberKeys()
            SecureField("Again", text: $again).numberKeys()
            Button("Cancel", role: .cancel) {}
            Button("Save") { if pin.count >= 4, pin == again { app.lock.setPin(pin) } else { app.report("The two PINs differ or are too short.") } }
        }
        SecurityCheck()
        Section {
            Toggle("Show starred hosts in widgets", isOn: $widgets).onChange(of: widgets) { SharedHosts.isOn = widgets; SharedHosts.update(app) }
        } footer: { Hint("Widgets cannot read the encrypted vault. The names of starred hosts are then stored outside of it on this device; addresses and logins never are.") }
        #if os(macOS) && DIRECT
        Section { Toggle("Use the keys of the system’s SSH agent", isOn: $agent).onChange(of: agent) { app.attempt { try app.core.setLocalPreference(name: "use_system_agent", value: agent ? "on" : "off"); try app.core.setLocalPreference(name: "system_agent", value: agent ? ProcessInfo.processInfo.environment["SSH_AUTH_SOCK"] ?? "" : "") } } }
            .onAppear { agent = (try? app.core.localPreference(name: "use_system_agent")) != "off" }
        #endif
        Section("How Your Data Is Protected") {
            Text("Everything is stored encrypted on this device; the key is in the Keychain. What is synced is encrypted before it leaves the device, so whoever runs the servers in between cannot read it.").font(.callout)
        }
    }
}

private struct AssistantSettings: View {
    @Environment(AppModel.self) private var app
    @State private var key = ""
    var body: some View {
        let name = assistantName(apiKey: key)
        Section {
            if app.hasAssistant { LabeledContent("Assistant", value: app.assistantTitle ?? "Unknown Key"); Button("Remove Key", role: .destructive) { app.setAssistantKey(nil) } } else {
                SecretField(title: "Anthropic or OpenAI API key", text: $key)
                if !key.isEmpty, name == nil { Text("Keys from Anthropic start with “sk-ant-”, keys from OpenAI with “sk-”.").font(.callout).foregroundStyle(Look.warn) }
                Button(name.map { "Use \($0)" } ?? "Save") { app.setAssistantKey(key); key = "" }.disabled(name == nil)
                Link("Get a key from Anthropic", destination: URL(string: "https://platform.claude.com")!)
                Link("Get a key from OpenAI", destination: URL(string: "https://platform.openai.com/api-keys")!)
            }
        } footer: {
            Text("The assistant writes commands from a description and explains output. It uses your own key from Anthropic (Claude) or OpenAI (ChatGPT), and they bill you directly. Your description, the system of the host and the current folder are sent; the text on the screen only when you ask for an explanation. Both keep requests for up to 30 days. No command runs without you.")
        }
    }
}
private struct AboutSettings: View {
    var body: some View {
        Section { LabeledContent(Product.name, value: Product.version); LabeledContent("Collected data", value: "None") } footer: { Hint("No usage data, no crash reports, no advertising.") }
        Section("Made With") {
            Text("SwiftTerm (MIT), russh (Apache 2.0), SQLite, and further open source software. The complete list with all licences is in the file Licenses.txt inside the app.").font(.callout)
            if let u = Bundle.main.url(forResource: "Licenses", withExtension: "txt"), let t = try? String(contentsOf: u, encoding: .utf8) { DisclosureGroup("Licences") { Text(t).font(.caption.monospaced()).textSelection(.enabled) } }
        }
    }
}
