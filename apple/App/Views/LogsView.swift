import AppLogic
import SwiftUI

struct LogsView: View {
    fileprivate enum Order: String { case date, device, host, saved }
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @Environment(\.horizontalSizeClass) private var size
    @AppStorage("logOrder") private var order = Order.date
    @AppStorage("logUpward") private var upward = false
    @State private var search = ""
    @State private var found: Set<String>?
    @State private var bookmarked = false
    @State private var commenting: SessionLogEntry?
    @State private var deleting: SessionLogEntry?
    @State private var clears = false
    var body: some View {
        let list = shown
        ZStack {
            if app.library.logs.isEmpty { Nothing(title: "No Logs", symbol: HomeSection.logs.symbol, text: "What happens in a terminal is saved here by itself: the last session of every host, and all those with a bookmark. Settings › Logs switches it off.") } else {
                Page {
                    if list.isEmpty { Text(search.isEmpty ? bookmarked ? "Nothing has a bookmark." : "The logs are in a vault that is hidden." : "No log has these words.").foregroundStyle(Look.textSoft) }
                    else if size == .compact { LazyVStack(spacing: 8) { ForEach(list, content: card) } }
                    else {
                        VStack(spacing: 0) {
                            head
                            LazyVStack(spacing: 0) { ForEach(list) { l in Divider().overlay(Look.line); LogRow(log: l, open: { window.openLog(l) }) { items(l) } } }
                        }
                        .raised().clipShape(.rect(cornerRadius: Look.cardRadius))
                    }
                }
            }
        }
        .navigationTitle("Logs")
        .toolbar {
            BarItem {
                BarMenu(title: "More", symbol: "ellipsis") {
                    if size == .compact {
                        Picker("Order", selection: $order) { Text("Newest First").tag(Order.date); Text("By Host").tag(Order.host); Text("By Device").tag(Order.device); Text("Bookmarked First").tag(Order.saved) }
                    }
                    Toggle("Only Bookmarked", systemImage: "bookmark", isOn: $bookmarked)
                    VaultFilter()
                    Divider()
                    Button("Delete All Without a Bookmark…", systemImage: "trash", role: .destructive) { clears = true }
                }
            }
        }
        .searches($search)
        .task(id: search) {
            guard !search.isEmpty else { found = nil; return }
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled else { return }
            let (core, q) = (app.core, search)
            let r = await Task.detached { try? core.searchLogs(query: q) }.value
            if !Task.isCancelled { found = Set((r ?? []).map(\.id)) }
        }
        .commentsLog($commenting)
        .confirmationDialog("Delete this log?", isPresented: Binding { deleting != nil } set: { if !$0 { deleting = nil } }) { Button("Delete", role: .destructive) { if let d = deleting { app.deleteLogs([d]) } } }
        .confirmationDialog("Delete all logs without a bookmark?", isPresented: $clears) { Button("Delete", role: .destructive) { app.deleteLogs(app.library.logs.filter { !$0.value.bookmarked }) } }
    }
    /// The library has the newest first.
    private var shown: [SessionLogEntry] {
        let l = app.library.logs.filter { (!bookmarked || $0.value.bookmarked) && !app.library.hiddenVaults.contains($0.vaultId) && found?.contains($0.id) != false }
        func by(_ key: (SessionLogEntry) -> String) -> [SessionLogEntry] {
            l.sorted { a, b in
                let c = key(a).localizedStandardCompare(key(b))
                return c == .orderedSame ? a.value.startedAt > b.value.startedAt : c == .orderedAscending
            }
        }
        let sorted = switch order {
        case .date: l
        case .device: by(\.value.deviceTitle)
        case .host: by(\.value.title)
        case .saved: l.filter(\.value.bookmarked) + l.filter { !$0.value.bookmarked }
        }
        return upward && size != .compact ? sorted.reversed() : sorted
    }
    private var head: some View {
        LogColumns(date: { title("Date", .date) }, device: { title("Device", .device) }, host: { title("Host", .host) }, saved: { title("Saved", .saved) }, more: {})
            .padding(.vertical, Look.row).background(Look.hover.opacity(0.5))
    }
    private func title(_ t: String, _ o: Order) -> some View {
        Button { if order == o { upward.toggle() } else { (order, upward) = (o, false) } } label: {
            HStack(spacing: 4) {
                Text(t)
                if order == o { Image(systemName: upward == (o == .date) ? "chevron.up" : "chevron.down").imageScale(.small) }
            }
            .font(.callout.weight(.medium)).foregroundStyle(order == o ? AnyShapeStyle(.primary) : AnyShapeStyle(Look.textSoft)).contentShape(.rect)
        }
        .buttonStyle(.plain).accessibilityLabel("Sort by \(t)").accessibilityAddTraits(order == o ? .isSelected : [])
    }
    private func card(_ l: SessionLogEntry) -> some View {
        ItemCard(title: l.value.title, detail: "\(l.value.day), \(l.value.isRunning ? "now" : l.value.from)" + (l.value.comment.isEmpty ? " · \(l.value.deviceTitle)" : " · \(l.value.comment)")) { window.openLog(l) } mark: { LogIcon(log: l.value, size: Look.icon) } extra: { BookmarkButton(log: l) } items: { items(l) }
            .accessibilityIdentifier("log-\(l.value.title)")
    }
    @ViewBuilder private func items(_ l: SessionLogEntry) -> some View {
        Button("Open", systemImage: "text.page") { window.openLog(l) }
        if let h = l.value.hostId, app.library.host(h) != nil { Button("Connect", systemImage: "terminal") { window.openHost(h) } }
        Divider()
        Button(l.value.bookmarked ? "Remove Bookmark" : "Bookmark", systemImage: l.value.bookmarked ? "bookmark.slash" : "bookmark") { app.bookmark(l, !l.value.bookmarked) }
        Button(l.value.comment.isEmpty ? "Add Comment…" : "Edit Comment…", systemImage: "text.bubble") { commenting = l }
        Divider()
        Button("Delete…", systemImage: "trash", role: .destructive) { deleting = l }
    }
}

extension SessionLog {
    var isRunning: Bool { endedAt == 0 }
    fileprivate var deviceTitle: String { deviceName.isEmpty ? device : deviceName }
    fileprivate var day: String {
        let (c, d) = (Calendar.current, startedAt.date)
        if c.isDateInToday(d) { return "Today" }
        if c.isDateInYesterday(d) { return "Yesterday" }
        return c.isDate(d, equalTo: .now, toGranularity: .year) ? d.formatted(.dateTime.day().month(.abbreviated)) : d.formatted(.dateTime.day().month(.abbreviated).year())
    }
    fileprivate var from: String { startedAt.date.formatted(date: .omitted, time: .shortened) }
    fileprivate var times: String {
        if isRunning { return "\(from) – now" }
        // Past midnight the time alone is still clear.
        return "\(from) – \(endedAt - startedAt < 86_400 ? endedAt.date.formatted(date: .omitted, time: .shortened) : endedAt.date.formatted(.dateTime.day().month(.abbreviated).hour().minute()))"
    }
    fileprivate var way: String {
        let name = switch self.protocol {
        case .ssh: "ssh"
        case .mosh: "mosh"
        case .telnet: "telnet"
        case .serial: "serial"
        case .local: "local"
        case nil: ""
        }
        return [name, username ?? ""].filter { !$0.isEmpty }.joined(separator: ", ")
    }
}

extension AppModel {
    /// Only this field, so that a log that is still written keeps the rest.
    fileprivate func set(_ l: SessionLogEntry, _ fields: some Encodable) {
        change([.sessionLog]) { try core.updateFields(vaultId: l.vaultId, kind: .sessionLog, id: l.id, json: String(decoding: try JSONEncoder().encode(fields), as: UTF8.self)) }
    }
    fileprivate func bookmark(_ l: SessionLogEntry, _ on: Bool) { set(l, ["bookmarked": on]) }
    fileprivate func deleteLogs(_ l: [SessionLogEntry]) { change([.sessionLog]) { for e in l { try core.delete(vaultId: e.vaultId, id: e.id, withContents: true) } } }
}

private struct LogColumns<A: View, B: View, C: View, D: View, E: View>: View {
    @ViewBuilder let date: A
    @ViewBuilder let device: B
    @ViewBuilder let host: C
    @ViewBuilder let saved: D
    @ViewBuilder let more: E
    var body: some View {
        HStack(spacing: 16) {
            date.frame(width: 170, alignment: .leading)
            device.frame(maxWidth: .infinity, alignment: .leading)
            host.frame(maxWidth: .infinity, alignment: .leading)
            saved.frame(width: 64)
            HStack(spacing: 0) { more }.frame(width: 28)
        }
        .padding(.horizontal, 16)
    }
}
private struct LogIcon: View {
    let log: SessionLog
    let size: Double
    @Environment(AppModel.self) private var app
    var body: some View {
        if let h = log.hostId.flatMap({ app.library.host($0) }) { HostIcon(host: h.value, size: size) } else { Badge(color: "#5D6480", size: size) { Image(systemName: log.hostId == nil ? "terminal" : "server.rack") } }
    }
}
private struct BookmarkButton: View {
    let log: SessionLogEntry
    @Environment(AppModel.self) private var app
    var body: some View {
        let on = log.value.bookmarked
        Button { app.bookmark(log, !on) } label: { Image(systemName: on ? "bookmark.fill" : "bookmark").foregroundStyle(on ? AnyShapeStyle(.tint) : AnyShapeStyle(Look.textFaint)).frame(width: 32, height: 32).contentShape(.rect) }
            .buttonStyle(.plain).help("Logs with a bookmark are kept").accessibilityLabel(on ? "Remove Bookmark" : "Bookmark")
    }
}
private struct LogRow<Items: View>: View {
    let log: SessionLogEntry
    let open: () -> Void
    @ViewBuilder let items: Items
    @State private var isOver = false
    var body: some View {
        let v = log.value
        LogColumns {
            two(v.day, v.times)
        } device: {
            Text(v.deviceTitle).lineLimit(1)
        } host: {
            HStack(spacing: 10) {
                LogIcon(log: v, size: 28)
                two(v.title, v.comment.isEmpty ? v.way : v.comment)
            }
            .actsAsButton(open).accessibilityIdentifier("log-\(v.title)")
        } saved: {
            BookmarkButton(log: log)
        } more: {
            CardMenu(name: v.title) { items }
        }
        .padding(.vertical, Look.row).environment(\.isOverCard, isOver).background(isOver ? Look.hover : .clear).contentShape(.rect).hoverEffectOnPad()
        #if os(macOS)
        .onHover { isOver = $0 }
        #endif
        .onTapGesture(perform: open).contextMenu { items }
    }
    private func two(_ a: String, _ b: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(a).fontWeight(.medium).lineLimit(1)
            if !b.isEmpty { Text(b).font(.callout).foregroundStyle(Look.textSoft).lineLimit(1) }
        }
    }
}

private struct Commenting: ViewModifier {
    @Binding var log: SessionLogEntry?
    @Environment(AppModel.self) private var app
    @State private var text = ""
    func body(content: Content) -> some View {
        content
            .onChange(of: log?.id) { text = log?.value.comment ?? "" }
            .alert("Comment", isPresented: Binding { log != nil } set: { if !$0 { log = nil } }, presenting: log) { l in
                TextField("What happened here?", text: $text)
                Button("Cancel", role: .cancel) {}
                Button("Save") { app.set(l, ["comment": text]) }
            } message: { l in if !l.value.bookmarked { Text("Without a bookmark, the next session replaces this log.") } }
    }
}
extension View { fileprivate func commentsLog(_ l: Binding<SessionLogEntry?>) -> some View { modifier(Commenting(log: l)) } }

struct SessionLogView: View {
    let tab: LogTab
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @Environment(\.horizontalSizeClass) private var size
    @State private var player: LogPlayer?
    @State private var view = TermView(nil)
    @State private var problem: String?
    @State private var plays = false
    @State private var commenting: SessionLogEntry?
    @State private var deletes = false
    @State private var file: TextFile?
    @State private var raw = false
    #if os(iOS)
    /// The lines of a wide terminal are too small to read on a phone.
    @State private var showsText = UIDevice.current.userInterfaceIdiom == .phone
    @State private var text: String?
    @State private var reader = LogText.Reader()
    #endif
    private var entry: SessionLogEntry { app.library.logs.first { $0.id == tab.entry.id } ?? tab.entry }
    var body: some View {
        let v = entry.value
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                if size != .compact { LogIcon(log: v, size: 22) }
                Text("\(v.day), \(v.times)").fontWeight(.medium)
                Text(([v.deviceTitle, v.way].filter { !$0.isEmpty } + (v.comment.isEmpty ? [] : [v.comment])).joined(separator: " · ")).foregroundStyle(Look.textSoft)
                Spacer(minLength: 0)
            }
            .font(.callout).lineLimit(1).padding(.horizontal, 16).padding(.vertical, Look.row)
            Divider()
            if let problem { Nothing(title: "Cannot Be Shown", symbol: "text.page.slash", text: problem) } else { screen }
        }
        .toolbar {
            BarItem { BookmarkButton(log: entry) }
            BarItem { BarButton(title: "Find", symbol: "magnifyingglass", press: find) }
            BarItem {
                BarMenu(title: "More", symbol: "ellipsis") {
                    #if os(iOS)
                    Toggle("As Plain Text", systemImage: "text.alignleft", isOn: $showsText)
                    #endif
                    Button("Play Again", systemImage: "play") { play() }.disabled(player == nil)
                    Button(v.comment.isEmpty ? "Add Comment…" : "Edit Comment…", systemImage: "text.bubble") { commenting = entry }
                    if let h = v.hostId, app.library.host(h) != nil { Button("Connect to Host", systemImage: "terminal") { window.openHost(h) } }
                    Divider()
                    Button("Copy All Text", systemImage: "doc.on.doc") { plain { Clipboard.text = $0 } }
                    Button("Export as Text…", systemImage: "square.and.arrow.up") { plain { raw = false; file = TextFile($0) } }
                    Button("Export with Colours…", systemImage: "square.and.arrow.up") { if let d = player?.data { raw = true; file = TextFile(data: d) } }.disabled(player == nil)
                    Divider()
                    Button("Delete…", systemImage: "trash", role: .destructive) { deletes = true }
                }
            }
        }
        .task { await load() }
        .onDisappear { TerminalViews.end(view) }
        .commentsLog($commenting)
        .confirmationDialog("Delete this log?", isPresented: $deletes) { Button("Delete", role: .destructive) { app.deleteLogs([entry]); window.closeTab(tab.id) } }
        .fileExporter(isPresented: Binding { file != nil } set: { if !$0 { file = nil } }, document: file, contentType: raw ? .data : .plainText, defaultFilename: v.title) { if case .failure(let e) = $0 { app.report(e) } }
        #if os(iOS)
        .onChange(of: window.showsFind) { if $1, showsText { window.showsFind = false; reader.find() } }
        .task(id: showsText) { if showsText, text == nil { plain { text = $0 } } }
        #endif
    }
    @ViewBuilder private var screen: some View {
        #if os(iOS)
        if showsText { ZStack { if let text { LogText(text: text, reader: reader) } else { Loading("Reading") } }.frame(maxHeight: .infinity) } else { terminal }
        #else
        terminal
        #endif
    }
    @ViewBuilder private var terminal: some View {
        let v = entry.value
        let theme = app.defaultTheme
        if window.showsFind { FindBar(view: view) }
        TerminalScreen(view: view, look: .init(theme: theme, fontName: app.preferences.fontName, fontSize: app.preferences.fontSize, cursor: app.preferences.cursor), preferences: preferences, fixedSize: .init(cols: max(20, v.columns), rows: max(5, v.rows), pixelWidth: 0, pixelHeight: 0))
            .padding(app.preferences.padding).background(Color(hex: theme.background), ignoresSafeAreaEdges: [])
            .accessibilityElement(children: .contain).accessibilityIdentifier("log-screen")
        if plays, let p = player { controls(p) }
    }
    /// The whole log can be scrolled, even if terminals keep less.
    private var preferences: Preferences {
        var p = app.preferences
        p.lineLimit = max(p.lineLimit, 20_000)
        return p
    }
    private func controls(_ p: LogPlayer) -> some View {
        HStack {
            Button { if p.fraction >= 1 { p.seek(0) }; p.playing.toggle() } label: { Image(systemName: p.playing ? "pause.fill" : "play.fill").frame(width: 24) }.accessibilityLabel(p.playing ? "Pause" : "Play")
            Slider(value: Binding { p.fraction } set: { p.seek($0) }).accessibilityLabel("Position")
            Picker("Speed", selection: Binding { p.speed } set: { p.speed = $0 }) { ForEach([0.5, 1, 2, 4, 8], id: \.self) { Text("\($0.formatted())×").tag($0) } }.labelsHidden().fixedSize()
            Button("Done") { p.playing = false; plays = false; Task { await p.showAll() } }
        }
        .padding(12)
    }
    private func load() async {
        guard player == nil else { return }
        let (core, e) = (app.core, tab.entry)
        do {
            let data = try await Task.detached { try core.readLog(vaultId: e.vaultId, id: e.id) }.value
            let p = LogPlayer(e, data: data)
            p.onReset = { [view] in view.resetScreen() }
            p.onOutput = { [view] in view.feed(byteArray: [UInt8]($0)[...]) }
            player = p
            await p.showAll()
        } catch { problem = error.userText ?? "This log could not be read." }
    }
    private func play() {
        guard let p = player else { return }
        #if os(iOS)
        showsText = false
        #endif
        p.seek(0)
        (plays, p.playing) = (true, true)
        Task {
            while plays {
                try? await Task.sleep(for: .milliseconds(33))
                p.advance(0.033)
            }
        }
    }
    private func find() {
        #if os(iOS)
        if showsText { return reader.find() }
        #endif
        window.showsFind.toggle()
    }
    private func plain(_ then: @escaping (String) -> Void) {
        let (core, e) = (app.core, tab.entry)
        Task {
            do { then(try await Task.detached { try core.readLogText(vaultId: e.vaultId, id: e.id) }.value) } catch { app.report(error) }
        }
    }
}

#if os(iOS)
/// The system's own text view: it stays quick with very long texts, and brings its own search.
private struct LogText: UIViewRepresentable {
    @MainActor final class Reader {
        fileprivate weak var view: UITextView?
        func find() { view?.findInteraction?.presentFindNavigator(showingReplace: false) }
    }
    let text: String
    let reader: Reader
    func makeUIView(context: Context) -> UITextView {
        let v = UITextView()
        (v.isEditable, v.isFindInteractionEnabled, v.alwaysBounceVertical) = (false, true, true)
        v.font = UIFontMetrics(forTextStyle: .footnote).scaledFont(for: .monospacedSystemFont(ofSize: 12, weight: .regular))
        v.adjustsFontForContentSizeCategory = true
        v.backgroundColor = .clear
        v.textContainerInset = .init(top: 12, left: 12, bottom: 12, right: 12)
        v.accessibilityIdentifier = "log-text"
        v.text = text
        reader.view = v
        return v
    }
    func updateUIView(_ v: UITextView, context: Context) { if v.text != text { v.text = text } }
}
#endif
