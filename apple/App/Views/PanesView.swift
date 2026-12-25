import AppLogic
import SwiftUI
import UniformTypeIdentifiers

struct TerminalTabView: View {
    let tab: TerminalTab
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @Environment(\.horizontalSizeClass) private var size

    var body: some View {
        VStack(spacing: 0) {
            if let c = app.color(of: tab) { Color(hex: c).frame(height: 2).accessibilityHidden(true) }
            if tab.broadcast { BroadcastBar(tab: tab) }
            if tab.focusMode {
                HStack(spacing: 0) {
                    PaneView(session: tab.session, tab: tab).id(tab.active)
                    Divider()
                    FocusList(tab: tab)
                }
            } else { grid }
        }
        // On a phone it fills the screen. Elsewhere it would shine through the sidebar.
        .background(Color(hex: app.look(tab.session).theme.background), ignoresSafeAreaEdges: size == .compact ? .all : .bottom)
    }
    private var grid: some View {
        GeometryReader { g in
            let l = tab.tree.layout(in: .init(x: 0, y: 0, width: g.size.width, height: g.size.height), gap: 5)
            ZStack(alignment: .topLeading) {
                ForEach(l.panes, id: \.leaf) { p in
                    if let s = tab.sessions[p.leaf] {
                        PaneView(session: s, tab: tab)
                            .frame(width: max(0, p.frame.width), height: max(0, p.frame.height))
                            .offset(x: p.frame.x, y: p.frame.y)
                    }
                }
                ForEach(l.dividers, id: \.path) { DividerHandle(divider: $0, tab: tab) }
            }
            .coordinateSpace(.named("panes"))
        }
    }
}

private struct DividerHandle: View {
    let divider: PaneTree<UUID>.Divider
    let tab: TerminalTab
    var body: some View {
        let d = divider, sideways = d.axis == .horizontal
        Rectangle().fill(.gray.opacity(0.25))
            .frame(width: sideways ? 1 : d.area.width, height: sideways ? d.area.height : 1)
            .frame(width: sideways ? 13 : d.area.width, height: sideways ? d.area.height : 13)
            .contentShape(.rect)
            .offset(x: sideways ? d.position - 6.5 : d.area.x, y: sideways ? d.area.y : d.position - 6.5)
            .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .named("panes")).onChanged { g in
                tab.setRatio(sideways ? (g.location.x - d.area.x) / d.area.width : (g.location.y - d.area.y) / d.area.height, at: d.path)
            })
            .onTapGesture(count: 2) { tab.balance() }
            .pointer(sideways: sideways)
            .accessibilityHidden(true)
    }
}
extension View {
    @ViewBuilder fileprivate func pointer(sideways: Bool) -> some View {
        #if os(macOS)
        onHover { inside in if inside { (sideways ? NSCursor.resizeLeftRight : .resizeUpDown).push() } else { NSCursor.pop() } }
        #else
        hoverEffect()
        #endif
    }
}

private struct BroadcastBar: View {
    let tab: TerminalTab
    var body: some View {
        HStack {
            Image(systemName: "dot.radiowaves.left.and.right")
            Text("Typing goes to \(tab.sessions.count - tab.excluded.count) of \(tab.sessions.count) terminals")
            Spacer()
            Button("Stop") { tab.broadcast = false }.controlSize(.small)
        }
        .font(.callout).padding(.horizontal, 12).padding(.vertical, 5).background(.orange.opacity(0.25)).foregroundStyle(.primary)
    }
}

private struct FocusList: View {
    let tab: TerminalTab
    @Environment(WindowModel.self) private var window
    var body: some View {
        ScrollView {
            VStack(spacing: 4) {
                ForEach(tab.ordered) { s in
                    Button { window.activate(s.id) } label: {
                        HStack { Dot(dot: s.dot); VStack(alignment: .leading) { Text(s.title).lineLimit(1); Text(s.windowTitle).font(.caption).foregroundStyle(.secondary).lineLimit(1) }; Spacer() }
                            .padding(8).background(s.id == tab.active ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: .rect(cornerRadius: 8)).contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(6)
        }
        .frame(width: 190).background(.bar)
    }
}

struct PaneView: View {
    let session: Session
    let tab: TerminalTab
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var pasting: String?
    @State private var fileTarget = false

    private var isActive: Bool { tab.active == session.id }

    var body: some View {
        let look = app.look(session)
        let view = TerminalViews.shared.view(session)
        VStack(spacing: 0) {
            if tab.sessions.count > 1 { header }
            if window.showsFind, isActive { FindBar(view: TerminalViews.shared.existing(session)) }
            if let w = session.watching { WatchBar(session: session, watching: w) }
            if let s = session.sharing { SharingBar(session: session, sharing: s) }
            ZStack(alignment: .bottomLeading) {
                TerminalScreen(view: view, look: look, preferences: app.preferences, fixedSize: session.watching?.size)
                    .padding(app.preferences.padding)
                    .background(Color(hex: look.theme.background).opacity(backgroundOpacity), ignoresSafeAreaEdges: [])
                    .simultaneousGesture(TapGesture().onEnded { if !isActive { window.activate(session.id) } })
                if session.asksPassword, session.hostId != nil { passwordButton }
                if isActive, !session.suggestions.isEmpty { SuggestionList(session: session, theme: look.theme) }
                StateCover(session: session)
                if let q = app.prompts.question(for: session.id) {
                    Color.black.opacity(0.3)
                    QuestionCard(question: q).id(q.id).frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .overlay(alignment: .top) { if window.showsAssistant, isActive { AssistantBar(session: session) } }
            .overlay(alignment: .topTrailing) { badges }
            .overlay { if fileTarget { DropHint() } }
            .overlay(alignment: .topLeading) { if isDemo { ScreenProbe(session: session) } }
        }
        .overlay { if tab.sessions.count > 1, isActive { Rectangle().strokeBorder(app.color(of: session).map { AnyShapeStyle(Color(hex: $0)) } ?? AnyShapeStyle(.tint), lineWidth: 1.5).allowsHitTesting(false) } }
        .opacity(tab.sessions.count > 1 && !isActive ? 0.88 : 1)
        .clipped()
        .dropDestination(for: URL.self) { files, _ in
            RootView.upload(files.filter(\.isFileURL), to: session, app)
            return true
        } isTargeted: { fileTarget = $0 }
        .onAppear {
            view.onPasteFiles = { [app] in RootView.upload($0, to: session, app) }
            view.confirmPaste = { pasting = $0 }
            if isActive, !window.showsPalette { Task { view.focus() } }
        }
        // The card with a question had the keyboard.
        .onChange(of: app.prompts.question(for: session.id)?.id) { _, now in if now == nil, isActive, !window.showsPalette { Task { view.focus() } } }
        .confirmationDialog("Paste \(pasting?.split(separator: "\n").count ?? 0) lines?", isPresented: Binding { pasting != nil } set: { if !$0 { pasting = nil } }, titleVisibility: .visible) {
            Button("Paste") { if let p = pasting { session.paste(p) } }
            Button("Cancel", role: .cancel) {}
        } message: { Text((pasting ?? "").prefix(400) + "\n\nThe shell may run each line at once.") }
        .accessibilityElement(children: .contain)
    }
    private var backgroundOpacity: Double {
        #if os(macOS)
        app.preferences.opacity
        #else
        1
        #endif
    }
    private var header: some View {
        let theme = app.look(session).theme, ink = Color(hex: theme.foreground)
        let color = app.color(of: session).map { Color(hex: $0) }
        return HStack(spacing: 6) {
            if let color { RoundedRectangle(cornerRadius: 2).fill(color).frame(width: 4, height: 13).accessibilityHidden(true) }
            Dot(dot: session.dot)
            Text(session.title).font(.caption).lineLimit(1)
            if tab.broadcast {
                Button { if !tab.excluded.insert(session.id).inserted { tab.excluded.remove(session.id) } } label: {
                    Image(systemName: tab.excluded.contains(session.id) ? "pencil.slash" : "dot.radiowaves.left.and.right")
                }
                .buttonStyle(.plain).foregroundStyle(tab.excluded.contains(session.id) ? AnyShapeStyle(ink.opacity(0.6)) : AnyShapeStyle(.orange)).help("Takes part in typing in all panes")
            }
            Spacer()
            if tab.focusMode == false { Button { tab.active = session.id; window.perform(.focusMode) } label: { Image(systemName: "arrow.up.left.and.arrow.down.right") }.buttonStyle(.plain).help("Enlarge") }
            Button { window.closePane(session.id) } label: { Image(systemName: "xmark") }.buttonStyle(.plain).accessibilityLabel("Close pane")
        }
        .foregroundStyle(ink.opacity(isActive ? 1 : 0.6))
        .padding(.horizontal, 10).frame(height: 28).background((color ?? ink).opacity(isActive ? 0.24 : 0.1)).background(Color(hex: theme.background))
        .draggable(TabDrag(pane: session.id))
        .dropDestination(for: TabDrag.self) { list, at in
            guard let d = list.first else { return false }
            if let p = d.pane, tab.sessions[p] != nil { tab.swap(p, session.id) } else if let t = d.tab { window.merge(tab: t, into: tab.id, beside: session.id, .horizontal, before: false) }
            return true
        }
        .contextMenu {
            Button("Own Tab") { window.detach(session.id) }
            Button("Make Panes Equal") { tab.balance() }
            Button("Close") { window.closePane(session.id) }
        }
    }
    private var passwordButton: some View {
        Button { window.activate(session.id); window.perform(.typePassword) } label: { Label("Type Saved Password", systemImage: "key.fill") }
            .buttonStyle(.primary).padding(12)
    }
    private var badges: some View {
        HStack {
            if let p = session.program, p.state == .working || p.state == .blocked { Label(p.message.isEmpty ? (p.state == .blocked ? "Needs input" : "Working") : p.message, systemImage: p.state == .blocked ? "hand.raised.fill" : "sparkles") }
            if let p = session.progress { ProgressView(value: Double(p), total: 100).frame(width: 70) }
        }
        .font(.caption).lineLimit(1).padding(.horizontal, 8).padding(.vertical, 4)
        .background { if session.program != nil || session.progress != nil { Capsule().fill(Look.raised) } }
        .padding(8).allowsHitTesting(false)
    }
}

struct DropHint: View {
    var text = "Drop to upload"
    var body: some View {
        RoundedRectangle(cornerRadius: 10).strokeBorder(.tint, style: .init(lineWidth: 2, dash: [8])).background(.tint.opacity(0.1))
            .overlay { Label(text, systemImage: "arrow.down.doc").font(.headline).padding(10).background(Look.raised, in: .capsule) }.padding(6).allowsHitTesting(false)
    }
}

private struct StateCover: View {
    let session: Session
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    var body: some View {
        switch session.state {
        case .connected: EmptyView()
        case .connecting(let attempt): progress(attempt > 1 ? "Connecting again (\(attempt))" : "Connecting")
        case .unreachable: banner("No answer from the server. It continues as soon as the network is back.", "wifi.exclamationmark", retry: "Reconnect")
        case .waiting(let reason, let seconds, _): banner("\(reason). Next try in \(seconds) s.", "clock.arrow.2.circlepath", retry: "Now")
        case .ended(let code, let signal): banner(signal.map { "Ended: \($0)" } ?? (code ?? 0 == 0 ? "The session ended." : "The session ended with code \(code!)."), "stop.circle", retry: session.isWatched ? nil : "Start Again")
        case .failed(let reason): banner(reason.prefix(1).uppercased() + reason.dropFirst(), "exclamationmark.triangle.fill", retry: "Try Again", editable: true)
        case .closed: banner("Not connected.", "stop.circle", retry: session.isWatched ? nil : "Connect")
        }
    }
    private func progress(_ title: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack { ProgressView().controlSize(.small); Text(title + "…").font(.headline); Spacer(); Button("Cancel") { window.closePane(session.id, asking: false) }.controlSize(.small) }
            ForEach(Array(session.steps.suffix(6).enumerated()), id: \.offset) { _, s in
                Label(s.text, systemImage: s.kind == .note ? "text.bubble" : s.kind == .authenticated ? "checkmark" : "chevron.right").font(.callout).foregroundStyle(.secondary).lineLimit(3)
            }
        }
        .padding(16).floating().padding(14).frame(maxWidth: 460)
    }
    private func banner(_ text: String, _ symbol: String, retry: String?, editable: Bool = false) -> some View {
        HStack(spacing: 12) {
            Image(systemName: symbol).foregroundStyle(Look.warn)
            Text(text).textSelection(.enabled)
            Spacer(minLength: 8)
            if editable, let h = session.hostId.flatMap({ app.library.host($0) }) { EditHostButton(host: h) }
            Button("Close") { window.closePane(session.id, asking: false) }
            if let retry { Button(retry) { session.reconnect() }.buttonStyle(.primary) }
        }
        .controlSize(.small).padding(14).floating().padding(12).frame(maxWidth: .infinity)
    }
}
private struct EditHostButton: View {
    let host: HostEntry
    @State private var edits = false
    var body: some View { Button("Edit Host") { edits = true }.sheet(isPresented: $edits) { HostEditor(entry: host) } }
}

struct QuestionCard: View {
    let question: Question
    @Environment(AppModel.self) private var app
    @State private var text = ""
    @State private var save = true
    @State private var texts: [String] = []
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            switch question.kind {
            case .hostKey(let k): hostKey(k)
            case .username(let host):
                head("User name for \(host)", "person")
                TextField("User name", text: $text).plainTyping().focused($focused).onSubmit(send)
                buttons
            case .password(let user, let host, let failed):
                head("Password for \(user)@\(host)", "lock")
                if failed { Text("That was not accepted. Try again.").foregroundStyle(Look.bad) }
                SecureField("Password", text: $text).focused($focused).onSubmit(send)
                Toggle("Save it for this host", isOn: $save)
                buttons
            case .passphrase(let key, let failed):
                head("Passphrase of the key “\(key)”", "key")
                if failed { Text("That was not right. Try again.").foregroundStyle(Look.bad) }
                SecureField("Passphrase", text: $text).focused($focused).onSubmit(send)
                Toggle("Save it with the key", isOn: $save)
                buttons
            case .keyboard(let name, let instructions, let prompts):
                head(name.isEmpty ? "The server asks" : name, "questionmark.bubble")
                if !instructions.isEmpty { Text(instructions).foregroundStyle(.secondary) }
                ForEach(Array(prompts.enumerated()), id: \.offset) { i, p in
                    let b = Binding { texts.indices.contains(i) ? texts[i] : "" } set: { if texts.indices.contains(i) { texts[i] = $0 } }
                    Text(p.text)
                    if p.echo { TextField("", text: b).plainTyping() } else { SecureField("", text: b).onSubmit(send) }
                }
                .onAppear { texts = Array(repeating: "", count: prompts.count) }
                buttons
            }
        }
        .textFieldStyle(.roundedBorder)
        .padding(20).frame(maxWidth: 440).floating(14).padding()
        .takesFocus($focused)
    }
    private func head(_ t: String, _ symbol: String) -> some View { Label(t, systemImage: symbol).font(.headline) }
    private var buttons: some View {
        HStack {
            Spacer()
            Button("Cancel", role: .cancel) { app.prompts.answer(question, .cancel) }.keyboardShortcut(.cancelAction)
            Button("Continue", action: send).buttonStyle(.primary)
        }
    }
    private func send() {
        if case .keyboard = question.kind { app.prompts.answer(question, .texts(texts)) } else { app.prompts.answer(question, .text(text, save: save)) }
    }
    @ViewBuilder private func hostKey(_ k: HostKeyInfo) -> some View {
        let name = k.port == 22 ? k.address : "\(k.address):\(k.port)"
        if case .changed(let known) = k.status {
            Label("The key of \(name) has changed", systemImage: "exclamationmark.shield.fill").font(.headline).foregroundStyle(Look.bad)
            Text("Either the server was set up again, or somebody is between you and it and could read everything. Continue only if you know why the key changed.").fixedSize(horizontal: false, vertical: true)
            Text("Known: " + known.joined(separator: ", ")).font(.caption.monospaced()).textSelection(.enabled)
        } else {
            Label("First connection to \(name)", systemImage: "checkmark.shield").font(.headline)
            Text("Compare the fingerprint with the one you got from the server's administrator, if you can.").fixedSize(horizontal: false, vertical: true)
        }
        // On one line each: a line break would put a hyphen into the fingerprint.
        VStack(alignment: .leading, spacing: 4) { Text(k.algorithm); Text(k.fingerprint).lineLimit(1).minimumScaleFactor(0.5) }
            .font(.callout.monospaced()).textSelection(.enabled).padding(10).frame(maxWidth: .infinity, alignment: .leading).background(.quaternary, in: .rect(cornerRadius: 8))
        HStack {
            Spacer()
            Button("Cancel", role: .cancel) { app.prompts.answer(question, .cancel) }.keyboardShortcut(.cancelAction)
            if case .changed = k.status { Button("Replace Key and Connect", role: .destructive) { app.prompts.answer(question, .yes) } } else {
                Button("Trust and Connect") { app.prompts.answer(question, .yes) }.buttonStyle(.primary)
            }
        }
    }
}

private struct SuggestionList: View {
    let session: Session
    let theme: ThemeColors
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(session.suggestions.enumerated()), id: \.offset) { i, s in
                HStack(spacing: 8) {
                    Image(systemName: symbol(s.kind)).frame(width: 16).foregroundStyle(Color.primary.opacity(0.6))
                    Text(s.title).font(.callout.monospaced()).lineLimit(1)
                    Text(s.detail).font(.caption).foregroundStyle(Color.primary.opacity(0.6)).lineLimit(1)
                }
                .padding(.horizontal, 10).frame(height: 26).frame(maxWidth: .infinity, alignment: .leading)
                .background(session.chosenSuggestion == i ? AnyShapeStyle(.tint.opacity(0.35)) : AnyShapeStyle(.clear))
                .contentShape(.rect).onTapGesture { session.accept(s) }
            }
        }
        .frame(maxWidth: 480).floating(8)
        .padding(10)
    }
    private func symbol(_ k: SuggestionKind) -> String {
        switch k {
        case .history: "clock"
        case .snippet: "curlybraces"
        case .command: "terminal"
        case .option: "minus"
        case .folder: "folder"
        case .file: "doc"
        }
    }
}

@MainActor @Observable
final class FindModel {
    static let shared = FindModel()
    var text = ""
    var caseSensitive = false
    var regex = false
    private(set) var result: (index: Int, total: Int)?
    @ObservationIgnored weak var view: TermView?
    func step(_ forward: Bool) { result = text.isEmpty ? nil : view?.find(text, forward: forward, caseSensitive: caseSensitive, regex: regex) }
    func end() { view?.endFind(); result = nil }
}
struct FindBar: View {
    let view: TermView?
    @Environment(WindowModel.self) private var window
    var body: some View {
        @Bindable var find = FindModel.shared
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            KeyField("Find", text: $find.text, submit: { find.step(false) }, escape: close)
            if let r = find.result { Text(r.total == 0 ? "Nothing" : "\(r.index) of \(r.total)").font(.caption).foregroundStyle(.secondary) }
            Toggle("Aa", isOn: $find.caseSensitive).help("Upper and lower case matter")
            Toggle(".*", isOn: $find.regex).help("Regular expression")
            Button { find.step(false) } label: { Image(systemName: "chevron.up") }.accessibilityLabel("Previous")
            Button { find.step(true) } label: { Image(systemName: "chevron.down") }.accessibilityLabel("Next")
            Button("Done", action: close)
        }
        .toggleStyle(.button).controlSize(.small).padding(.horizontal, 12).padding(.vertical, 6).background(.bar)
        .onAppear { find.view = view }
        .onDisappear { find.end() }
        .onChange(of: find.text) { find.step(false) }
        .onChange(of: find.caseSensitive) { find.step(false) }
        .onChange(of: find.regex) { find.step(false) }
    }
    private func close() { window.showsFind = false; window.focusTerminal() }
}

private struct WatchBar: View {
    let session: Session
    let watching: Session.Watching
    var body: some View {
        HStack {
            Image(systemName: "eye"); Text(watching.inControl ? "You can type" : "Watching")
            Text(watching.people.map(\.name).joined(separator: ", ")).foregroundStyle(.secondary).lineLimit(1)
            Spacer()
            if watching.inControl { Button("Stop Typing") { session.giveBackControl() } } else { Button("Ask to Type") { session.askControl() } }
        }
        .font(.callout).controlSize(.small).padding(.horizontal, 12).padding(.vertical, 5).background(.bar)
    }
}
private struct SharingBar: View {
    let session: Session
    let sharing: Session.Sharing
    @Environment(WindowModel.self) private var window
    var body: some View {
        VStack(spacing: 4) {
            HStack {
                Image(systemName: "person.2.wave.2.fill").foregroundStyle(.green)
                Text(sharing.people.isEmpty ? "Shared. Nobody is watching yet." : "Watched by " + sharing.people.map(\.name).joined(separator: ", ")).lineLimit(1)
                Spacer()
                if sharing.controller != nil { Button("Take Control Back") { session.giveControl(nil) } }
                Button("People…") { window.showsShare = true }
                Button("Stop") { session.stopSharing() }
            }
            ForEach(sharing.asking, id: \.id) { p in
                HStack { Text("\(p.name) asks to type").bold(); Spacer(); Button("Decline") { session.decline(p.id) }; Button("Allow") { session.giveControl(p.id) }.buttonStyle(.primary) }
            }
        }
        .font(.callout).controlSize(.small).padding(.horizontal, 12).padding(.vertical, 5).background(.bar)
    }
}

struct ShareView: View {
    let session: Session
    @Environment(AppModel.self) private var app
    @State private var openControl = false
    var body: some View {
        Panel(title: "Share Terminal", width: 480, height: 460) {
            GroupedForm {
                if let s = session.sharing {
                    Section("Invitation") {
                        Text(s.link).font(.callout.monospaced()).textSelection(.enabled).lineLimit(3)
                        HStack { Button("Copy Link") { Clipboard.copySecret(s.link) }; if let u = URL(string: s.link) { ShareLink(item: u) { Text("Share…") } } }.buttonStyle(.bordered)
                        Text("Whoever has the link sees this terminal, in the app or a browser. The server only passes on encrypted data.").font(.callout).foregroundStyle(.secondary)
                    }
                    Section("Watching") {
                        if s.people.isEmpty { Text("Nobody yet").foregroundStyle(.secondary) }
                        ForEach(s.people, id: \.id) { p in
                            HStack {
                                Text(p.name)
                                Spacer()
                                if s.controller == p.id { Button("Stop Typing") { session.giveControl(nil) } } else { Button("Let Type") { session.giveControl(p.id) } }
                                Button("Send Away", role: .destructive) { session.sendAway(p.id) }
                            }
                            .buttonStyle(.bordered)
                        }
                    }
                    Button("Stop Sharing", role: .destructive) { session.stopSharing() }
                } else {
                    Section {
                        Toggle("Everybody may type at once", isOn: $openControl)
                        WorkButton("Create Link") { try await session.share(openControl: openControl) }
                    } footer: { Hint("Others see everything this terminal shows from now on. With typing allowed, they can do on the server what you can do.") }
                }
            }
        }
    }
}

private struct AssistantBar: View {
    let session: Session
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var text = ""
    @State private var busy = false
    @State private var found: CommandSuggestion?
    @State private var answer: String?
    @State private var work: Task<Void, Never>?

    var body: some View {
        let explains = window.assistantExplains
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Image(systemName: "sparkles").foregroundStyle(.tint)
                KeyField(explains ? "What do you want to know about this output?" : "Describe what you want to do", text: $text, submit: ask, escape: close)
                if busy { ProgressView().controlSize(.small) }
                Button { close() } label: { Image(systemName: "xmark") }.buttonStyle(.plain).foregroundStyle(.secondary).accessibilityLabel("Close")
            }
            if explains { Text("The visible text, or what is selected, is sent to \(app.assistantTitle ?? "the assistant") with your question.").font(.caption).foregroundStyle(.secondary) }
            if let f = found {
                Text(f.command).font(.body.monospaced()).textSelection(.enabled).padding(8).frame(maxWidth: .infinity, alignment: .leading).background(.quaternary, in: .rect(cornerRadius: 6))
                Text(f.explanation).font(.callout).foregroundStyle(.secondary)
                if f.destructive || isDestructiveCommand(command: f.command) { Label("This can delete or overwrite something. Read it before running it.", systemImage: "exclamationmark.triangle.fill").font(.callout).foregroundStyle(Look.warn) }
                HStack {
                    Spacer()
                    Button("Copy") { Clipboard.text = f.command }
                    Button("Insert") { session.insert(f.command, run: false); close() }.buttonStyle(.primary)
                }
            }
            if let a = answer { ScrollView { Text(LocalizedStringKey(a)).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) }.frame(maxHeight: 260) }
        }
        .padding(14).floating().padding(12).frame(maxWidth: 620)
        .onDisappear { work?.cancel() }
        .onChange(of: window.assistantExplains) { (found, answer) = (nil, nil) }
    }
    private func ask() {
        let explains = window.assistantExplains
        guard explains || !text.isEmpty else { return }
        (busy, found, answer) = (true, nil, nil)
        work = Task {
            do {
                if explains {
                    answer = try await app.explainOutput(text.isEmpty ? "What does this mean, and what should I do?" : text, for: session, text: TerminalViews.shared.existing(session)?.selectedText)
                } else { found = try await app.suggestCommand(text, for: session) }
            } catch { app.report(error) }
            busy = false
        }
    }
    private func close() { window.showsAssistant = false; window.focusTerminal() }
}

/// Lets the user interface tests read the terminal. Only with `-demo`.
private struct ScreenProbe: View {
    let session: Session
    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.5)) { _ in
            let text = session.surface?.visibleText ?? ""
            Text(text).font(.system(size: 1)).foregroundStyle(.clear).frame(width: 2, height: 2).clipped()
                .accessibilityIdentifier("screen").accessibilityLabel(text)
        }
        .allowsHitTesting(false)
    }
}
