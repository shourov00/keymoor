import AppLogic
import SwiftUI

extension LogSource {
    var name: String {
        switch self {
        case .journal: "Everything (system journal)"
        case .kernel: "Kernel"
        case .service(let n): n.replacingOccurrences(of: ".service", with: "")
        case .file(let p): p
        case .container(let n): n
        case .containers(let n): n.joined(separator: ", ")
        }
    }
}
private extension LogPlace {
    var title: String {
        var (name, facts) = (source.name, [String]())
        if case .file(let p) = source {
            let u = p as NSString
            (name, facts) = (u.lastPathComponent, [u.deletingLastPathComponent])
        }
        if let size { facts.append(size.bytes) }
        return facts.isEmpty ? name : "\(name)  (\(facts.joined(separator: ", ")))"
    }
}
private struct Places: View {
    let title: String
    let list: [LogPlace]
    var body: some View { if !list.isEmpty { Section(title) { ForEach(list, id: \.source) { Text($0.title).tag(LogSource?.some($0.source)) } } } }
}
private struct WithPlaces<Content: View>: View {
    let server: ServerWatch
    @ViewBuilder let content: (LogPlaces) -> Content
    @State private var problem = ""
    @State private var turn = 0
    var body: some View {
        ZStack {
            if let p = server.places { content(p) } else if problem.isEmpty { Loading("Looking for logs…") } else {
                Nothing(title: "The Logs Could Not Be Listed", symbol: "text.book.closed", text: problem, button: "Try Again") { turn += 1 }
            }
        }
        .task(id: "\(turn) \(server.places == nil)") {
            guard server.places == nil else { return }
            problem = ""
            do { try await server.findLogs() } catch { if !Task.isCancelled { problem = error.userText ?? "" } }
        }
    }
}

struct LogPage: View {
    let server: ServerWatch
    @Environment(WindowModel.self) private var window
    @State private var asks = false
    @State private var path = ""
    var body: some View {
        WithPlaces(server: server) { p in
            let list = p.places
            if let source = window.dashboardLog ?? (list.first(where: \.readable) ?? list.first)?.source {
                VStack(alignment: .leading, spacing: 12) {
                    if p.incomplete { AsRoot(server, "This user cannot read every log on this server.") }
                    LogView(server: server, source: source) { picker(source, list) }.id("\(source) \(server.isRoot)")
                }
                .padding(.horizontal, Look.side).padding(.vertical, 14)
            } else { Nothing(title: "No Logs Found", symbol: "text.book.closed", text: "", button: "Read a File…") { asks = true } }
        }
        .alert("Read Another File", isPresented: $asks) {
            TextField("/var/www/app/storage/logs/app.log", text: $path).plainTyping()
            Button("Cancel", role: .cancel) {}
            Button("Read") { let t = path.trimmingCharacters(in: .whitespaces); if !t.isEmpty { window.dashboardLog = .file(path: t) } }
        } message: { Text("Path on the server") }
    }
    private func picker(_ source: LogSource, _ list: [LogPlace]) -> some View {
        HStack(spacing: 6) {
            Picker("Log", selection: Binding<LogSource?> { source } set: { window.dashboardLog = $0 }) {
                if !list.contains(where: { $0.source == source }) { Text(source.name).tag(LogSource?.some(source)) }
                Places(title: "System", list: list.filter { $0.source == .journal || $0.source == .kernel })
                Places(title: "Services", list: list.filter { if case .service = $0.source { true } else { false } })
                Places(title: "Containers", list: list.filter { if case .container = $0.source { true } else { false } })
                Places(title: "Files", list: list.filter { $0.isFile && $0.readable })
                Places(title: "Files Only an Administrator Can Read", list: list.filter { $0.isFile && !$0.readable })
            }
            .labelsHidden().frame(maxWidth: 320)
            Button { asks = true } label: { Image(systemName: "doc.text.magnifyingglass") }.help("Read another file").accessibilityLabel("Read another file")
        }
    }
}
private extension LogPlace { var isFile: Bool { if case .file = source { true } else { false } } }

private struct LogView<Pick: View>: View {
    let server: ServerWatch
    let source: LogSource
    @ViewBuilder let pick: Pick
    @Environment(AppModel.self) private var app
    @State private var reader: LogReader?
    @State private var text = ""
    @State private var level: LogLevel?
    @State private var searching = false
    @State private var follows = true
    @State private var lastTop: Double?
    @State private var file: TextFile?

    private struct Row: Identifiable { let id: Int; let line: LogLine; let day: Date? }
    private struct Spot: Equatable { let top, below: Double }

    var body: some View {
        let all = reader?.search?.lines ?? reader?.lines ?? []
        let shown = LogReader.filter(all, level: level, text: text)
        VStack(alignment: .leading, spacing: 8) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) { pick; field.frame(minWidth: 220); levels; tools(shown) }
                VStack(alignment: .leading, spacing: 8) { HStack { pick; Spacer(minLength: 0); tools(shown) }; HStack { field; levels } }
            }
            status(all.count, shown.count)
            lines(shown, all.isEmpty)
        }
        .onAppear {
            let r = LogReader(server, source)
            reader = r
            r.start()
        }
        .onDisappear { reader?.stop() }
        .fileExporter(isPresented: Binding { file != nil } set: { if !$0 { file = nil } }, document: file, contentType: .plainText, defaultFilename: source.name.replacingOccurrences(of: "[^A-Za-z0-9.-]+", with: "_", options: .regularExpression)) { if case .failure(let e) = $0 { app.report(e) } }
    }
    private var field: some View {
        FilterField(prompt: "Filter, or press Return to search the whole log", text: $text) { search() }.onChange(of: text) { if text.isEmpty { reader?.backToLive() } }
    }
    private var levels: some View {
        Picker("Level", selection: $level) { Text("All").tag(LogLevel?.none); Text("Warnings").tag(LogLevel?.some(.warning)); Text("Errors").tag(LogLevel?.some(.error)) }.pickerStyle(.segmented).labelsHidden().fixedSize()
    }
    private func tools(_ shown: [LogReader.Line]) -> some View {
        HStack(spacing: 6) {
            let paused = reader?.isPaused == true
            Button { reader?.isPaused.toggle() } label: { Image(systemName: paused ? "play.fill" : "pause.fill") }.disabled(reader?.search != nil).help(paused ? "Go on" : "Pause").accessibilityLabel(paused ? "Go on" : "Pause")
            Button { file = TextFile(shown.map { l in [l.line.at.map { Date(timeIntervalSince1970: $0).ISO8601Format() }, l.line.program, l.line.text].compactMap { $0 }.joined(separator: " ") + "\n" }.joined()) } label: { Image(systemName: "square.and.arrow.down") }
                .disabled(shown.isEmpty).help("Save what is shown").accessibilityLabel("Save what is shown")
        }
    }
    private func search() {
        let t = text.trimmingCharacters(in: .whitespaces)
        guard !t.isEmpty, let reader else { return }
        searching = true
        Task {
            do { try await reader.find(t); follows = true } catch { app.report(error) }
            searching = false
        }
    }
    @ViewBuilder private func status(_ all: Int, _ shown: Int) -> some View {
        HStack(spacing: 8) {
            if searching { ProgressView().controlSize(.small); Text("Searching the whole log…") } else if let s = reader?.search {
                Image(systemName: "doc.text.magnifyingglass")
                Text("\(s.lines.count >= LogReader.found ? "The last \(LogReader.found.formatted()) lines" : Words.count(s.lines.count, "line")) with “\(s.text)” in the whole log")
                Button("Back to Live") { text = ""; reader?.backToLive() }.buttonStyle(.borderless)
            } else if let r = reader {
                switch r.state {
                case .opening: ToneDot(tone: .info); Text("Opening")
                case .ended: ToneDot(tone: .bad); Text(r.problem.isEmpty ? "Ended" : Words.sentence(r.problem)).lineLimit(2); Button("Read Again") { r.start() }.buttonStyle(.borderless)
                case .live:
                    ToneDot(tone: r.isPaused ? .warn : .ok)
                    Text(r.isPaused ? "Paused" : "Live")
                    Text(shown == all ? Words.count(all, "line") : "\(shown.formatted()) of \(Words.count(all, "line"))").foregroundStyle(Look.textFaint).monospacedDigit()
                    if !r.problem.isEmpty { Text(Words.sentence(r.problem)).lineLimit(1) }
                }
            }
        }
        .font(.callout).foregroundStyle(Look.textSoft).frame(minHeight: 22)
    }
    private func rows(_ l: [LogReader.Line]) -> [Row] {
        var day = Int.min
        let zone = Double(TimeZone.current.secondsFromGMT())
        return l.map { x in
            guard let at = x.line.at else { return .init(id: x.id, line: x.line, day: nil) }
            let d = Int(((at + zone) / 86400).rounded(.down))
            defer { day = d }
            return .init(id: x.id, line: x.line, day: d == day ? nil : Date(timeIntervalSince1970: at))
        }
    }
    private func lines(_ shown: [LogReader.Line], _ empty: Bool) -> some View {
        let mark = reader?.search?.text ?? text.trimmingCharacters(in: .whitespaces)
        return ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(rows(shown)) { r in
                        VStack(alignment: .leading, spacing: 0) {
                            if let d = r.day { Text(d, format: .dateTime.weekday(.abbreviated).day().month(.abbreviated)).font(.caption.weight(.semibold)).foregroundStyle(Look.textFaint).padding(.vertical, 6) }
                            LineView(line: r.line, mark: mark)
                        }
                    }
                    Color.clear.frame(height: 1).id("end")
                }
                .padding(.horizontal, 12).padding(.vertical, 6)
                .onGeometryChange(for: Spot.self) { g in
                    let f = g.frame(in: .scrollView)
                    return .init(top: f.minY, below: f.maxY - (g.bounds(of: .scrollView)?.height ?? 0))
                } action: { new in
                    // New lines make it longer, which is not the same as scrolling up.
                    if new.below < 24 { follows = true } else if let lastTop, new.top > lastTop + 1 { follows = false }
                    lastTop = new.top
                }
                if shown.isEmpty, reader?.state == .live { Text(empty ? "Nothing was written here yet." : "No line matches.").foregroundStyle(Look.textFaint).padding(20) }
            }
            .defaultScrollAnchor(.bottom)
            .onChange(of: shown.last?.id) { if follows { scroll.scrollTo("end", anchor: .bottom) } }
            .overlay(alignment: .bottomTrailing) {
                if !follows { Button("Newest", systemImage: "arrow.down") { follows = true; scroll.scrollTo("end", anchor: .bottom) }.buttonStyle(.primary).padding(14) }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Look.field, in: .rect(cornerRadius: Look.Radius.medium)).clipShape(.rect(cornerRadius: Look.Radius.medium))
        .overlay { RoundedRectangle(cornerRadius: Look.Radius.medium).strokeBorder(Look.line).allowsHitTesting(false) }
        .accessibilityLabel("Lines of \(source.name)")
    }
}
private struct LineView: View {
    let line: LogLine
    let mark: String
    @State private var open = false
    var body: some View {
        let tone: Tone = line.level == .error ? .bad : line.level == .warning ? .warn : .none
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(line.at.map { Date(timeIntervalSince1970: $0).formatted(.dateTime.hour(.twoDigits(amPM: .omitted)).minute(.twoDigits).second(.twoDigits)) } ?? "").foregroundStyle(Look.textFaint).frame(width: 66, alignment: .leading)
            Text(tone == .bad ? "E" : tone == .warn ? "W" : "").fontWeight(.bold).foregroundStyle(tone.ink).frame(width: 10).accessibilityLabel(tone == .bad ? "Error" : tone == .warn ? "Warning" : "")
            (Text(line.program.map { $0 + " " } ?? "").foregroundColor(Look.info) + Text(marked)).lineLimit(open ? nil : 1).frame(maxWidth: .infinity, alignment: .leading)
        }
        .font(.callout.monospaced()).padding(.vertical, 2.5).padding(.horizontal, 6)
        .background(tone == .none ? open ? Look.hover : .clear : tone.soft.opacity(0.6), in: .rect(cornerRadius: 4))
        .contentShape(.rect).onTapGesture { open.toggle() }
        .contextMenu { Button("Copy This Line", systemImage: "doc.on.doc") { Clipboard.text = line.text } }
    }
    private var marked: AttributedString {
        var t = AttributedString(open ? pretty ?? line.text : line.text)
        if !mark.isEmpty, let r = t.range(of: mark, options: .caseInsensitive) { t[r].backgroundColor = Look.warnSoft; t[r].foregroundColor = Look.warn }
        return t
    }
    private var pretty: String? {
        guard let at = line.text.firstIndex(where: { $0 == "{" || $0 == "[" }), let o = try? JSONSerialization.jsonObject(with: Data(line.text[at...].utf8)),
            let d = try? JSONSerialization.data(withJSONObject: o, options: [.prettyPrinted, .withoutEscapingSlashes])
        else { return nil }
        return line.text[..<at] + String(decoding: d, as: UTF8.self)
    }
}

struct WebPage: View {
    let server: ServerWatch
    @AppStorage("webMinutes") private var minutes = 1440
    var body: some View {
        WithPlaces(server: server) { p in
            @Bindable var server = server
            let logs = p.places.filter { $0.source != .journal && $0.source != .kernel }, web = logs.filter(\.web)
            let source = server.webLog ?? (web.first(where: \.readable) ?? web.first)?.source
            Page {
                HStack {
                    Picker("Log of the web server", selection: Binding { source } set: { server.webLog = $0 }) {
                        if source == nil { Text("Choose a log").tag(LogSource?.none) }
                        Places(title: "Web Servers", list: web)
                        Places(title: "Other Logs", list: logs.filter { !$0.web })
                    }
                    .labelsHidden().frame(maxWidth: 380)
                    Spacer()
                    Picker("Time", selection: $minutes) { Text("1 hour").tag(60); Text("24 hours").tag(1440); Text("7 days").tag(10080); Text("All").tag(0) }.pickerStyle(.segmented).labelsHidden().fixedSize()
                }
                if p.incomplete { AsRoot(server, "This user cannot read every log on this server.") }
                if let source {
                    Loader(server: server, on: AnyHashable("\(source) \(minutes)"), wait: "Reading the log…", root: "Only an administrator can read this log.") {
                        try await server.inspector.webReport(source: source, minutes: minutes == 0 ? nil : UInt32(minutes))
                    } content: { r, again, busy in Traffic(r: r, again: again, busy: busy) }
                    .id(source)
                } else { Nothing(title: "No Web Server Log Found", symbol: "globe", text: "Logs of nginx, Apache, Caddy and Traefik are found by themselves. If yours is somewhere else, or in a container, choose it above.").frame(minHeight: 260) }
            }
        }
    }
}
private struct Traffic: View {
    let r: WebReport
    let again: () -> Void
    let busy: Bool
    var body: some View {
        if r.requests == 0 {
            Nothing(title: r.strange > 0 ? "These Lines Are Not Requests" : "No Requests in This Time", symbol: "globe",
                text: r.strange > 0 ? "The log is not in a form that is understood: the usual form of nginx and Apache, or JSON of Caddy, nginx and Traefik." : "Choose a longer time or another log.", button: "Read Again", action: again).frame(minHeight: 260)
        } else {
            let errors = part(r.serverErrors), times = r.buckets.map { Date(timeIntervalSince1970: $0.at) }
            if r.cutOff { Note("This log is very large. Only its newest part was read, from \(Date(timeIntervalSince1970: r.from).formatted(date: .abbreviated, time: .shortened)) on.", tone: .warn) }
            Columns {
                Tile(name: "Requests", value: amount(r.requests), detail: r.robots > 0 ? "\(Words.percent(part(r.robots))) by robots" : "")
                Tile(name: "Visitors", value: amount(r.visitors), detail: "different addresses")
                Tile(name: "Server errors", value: amount(r.serverErrors), detail: "\(Words.percent(errors)) of all", tone: Tone(errors, warn: 1, bad: 5))
                Tile(name: "Sent", value: r.bytes.bytes, detail: "\((r.bytes / r.requests).bytes) each")
                Tile(name: "Answered in", value: r.timed ? Words.seconds(r.typical) : "–", detail: r.timed ? "95 of 100 within \(Words.seconds(r.slow))" : "not in this log")
            }
            TimeChart(title: "Requests", times: times, series: [
                .init(name: "Answered", color: Look.chart1, values: r.buckets.map { Double($0.fine) }),
                .init(name: "Refused or missing (4xx)", color: Look.chart3, values: r.buckets.map { Double($0.clientErrors) }),
                .init(name: "Server errors (5xx)", color: Look.chart2, values: r.buckets.map { Double($0.serverErrors) }),
            ], format: { amount(UInt64($0)) }, form: .bars, step: r.step, height: 200) { [("sent", r.buckets[$0].bytes.bytes)] }
            if r.timed {
                TimeChart(title: "Slow Answers", times: times.map { $0.addingTimeInterval(r.step / 2) }, series: [.init(name: "95 of 100 within", color: Look.chart1, values: r.buckets.map(\.slow))], format: { Words.seconds($0) }, form: .line, note: "95 of 100 requests were faster than this")
            }
            Columns(least: 380) {
                Pages(title: "Most Requested", list: r.pages, columns: ["Requests", "Errors", "Sent"]) { [amount($0.count), $0.errors > 0 ? amount($0.errors) : "", $0.bytes.bytes] }
                if r.timed { Pages(title: "Slowest", list: r.slowest, columns: ["Usually", "95 of 100", "Requests"]) { [Words.seconds($0.typical), Words.seconds($0.slow), amount($0.count)] } } else {
                    Box("Slowest") { Text("This log does not say how long answers took. With nginx, add `$request_time` to the end of your `log_format`; with Apache, add `%D` to `LogFormat`. New requests then show up here.").font(.callout).foregroundStyle(Look.textSoft) }
                }
                Pages(title: "With Server Errors", list: r.broken, columns: ["Errors", "Requests"], empty: "No page failed. Good.") { [amount($0.errors), amount($0.count)] }
                Ranking(title: "Asked for but Missing", list: rows(r.missing), empty: "Nothing was missing.", pick: copy)
                Ranking(title: "Addresses", list: rows(r.addresses), pick: copy)
                Ranking(title: "Answers", list: r.statuses.map { .init(name: $0.name, count: $0.count, detail: answers[$0.name] ?? "", tone: $0.name.hasPrefix("5") ? .bad : $0.name.hasPrefix("4") ? .warn : .ok) })
                Ranking(title: "Programs", list: rows(r.browsers))
                Ranking(title: "Came From", list: rows(r.referrers), empty: "No other site sent visitors.")
                if r.hosts.count > 1 { Ranking(title: "Sites", list: rows(r.hosts)) }
            }
            Button(action: again) { Label("Read Again", systemImage: "arrow.clockwise") }.disabled(busy)
        }
    }
    private func part(_ n: UInt64) -> Double { Double(n) / Double(max(1, r.requests)) * 100 }
}
@MainActor private func copy(_ t: String) { Clipboard.text = t }
private func rows(_ l: [Count]) -> [Ranking.Row] { l.map { .init(name: $0.name, count: $0.count) } }
private let answers = [
    "200": "fine", "201": "created", "204": "fine, empty", "206": "a part", "301": "moved", "302": "elsewhere", "304": "unchanged", "307": "elsewhere", "308": "moved", "400": "not understood", "401": "login needed", "403": "forbidden", "404": "missing",
    "405": "not allowed", "408": "took too long", "413": "too large", "429": "too many requests", "499": "visitor left", "500": "error in the site", "502": "site is down", "503": "overloaded or away", "504": "site is too slow",
]
private struct Pages: View {
    let title: String
    let list: [PageUse]
    let columns: [String]
    var empty = "Nothing"
    let values: (PageUse) -> [String]
    @State private var all = false
    var body: some View {
        Box(title) {
            if list.isEmpty { Text(empty).foregroundStyle(Look.textFaint) } else {
                Grid(alignment: .trailing, horizontalSpacing: 14, verticalSpacing: Look.row) {
                    GridRow { Text("Page").gridColumnAlignment(.leading); ForEach(columns, id: \.self) { Text($0) } }.font(.caption).foregroundStyle(Look.textFaint)
                    ForEach(all ? list : Array(list.prefix(10)), id: \.path) { p in
                        GridRow {
                            Text(p.path).font(.callout.monospaced()).lineLimit(1).truncationMode(.middle).frame(maxWidth: .infinity, alignment: .leading).help(p.path)
                            ForEach(Array(values(p).enumerated()), id: \.offset) { Text($1).fixedSize() }
                        }
                    }
                }
                .font(.callout).monospacedDigit()
                if list.count > 10 { Button(all ? "Show Less" : "Show \(list.count - 10) More") { all.toggle() }.buttonStyle(.borderless) }
            }
        }
    }
}

struct LoginPage: View {
    let server: ServerWatch
    @Environment(WindowModel.self) private var window
    @AppStorage("loginMinutes") private var minutes = 1440
    var body: some View {
        Page {
            HStack {
                Text("Logins over SSH").font(.headline)
                Spacer()
                Picker("Time", selection: $minutes) { Text("24 hours").tag(1440); Text("7 days").tag(10080); Text("30 days").tag(43200) }.pickerStyle(.segmented).labelsHidden().fixedSize()
            }
            Loader(server: server, on: AnyHashable(minutes), wait: "Reading logins…", root: "Only an administrator can read who logged in.") {
                try await server.inspector.loginReport(minutes: UInt32(minutes))
            } content: { r, again, busy in
                Columns {
                    Tile(name: "Failed", value: amount(r.failed), detail: r.failed > 0 ? "from \(Words.count(Int(r.addressCount), "address", "addresses"))" : "nobody tried")
                    Tile(name: "Logged in", value: amount(r.accepted), detail: r.logins.first.map { "last \(ago($0.at))" } ?? "nobody")
                    Tile(name: "Most persistent", value: r.addresses.first?.name ?? "–", detail: r.addresses.first.map { Words.count(Int($0.count), "attempt") } ?? "")
                }
                TimeChart(title: "Attempts", times: r.buckets.map { Date(timeIntervalSince1970: $0.at) }, series: [
                    .init(name: "Logged in", color: Look.chart1, values: r.buckets.map { Double($0.accepted) }), .init(name: "Failed", color: Look.chart2, values: r.buckets.map { Double($0.failed) }),
                ], format: { amount(UInt64($0)) }, form: .bars, step: r.step)
                Columns(least: 380) {
                    Box("Who Logged In") {
                        if r.logins.isEmpty { Text("Nobody in this time.").foregroundStyle(Look.textFaint) } else {
                            ScrollView {
                                Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: Look.row) {
                                    GridRow { Text("Name"); Text("From"); Text("With"); Text("When") }.font(.caption).foregroundStyle(Look.textFaint)
                                    ForEach(Array(r.logins.enumerated()), id: \.offset) { _, l in
                                        GridRow {
                                            Text(l.user).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                                            Text(l.address).font(.callout.monospaced()).textSelection(.enabled)
                                            Text(l.method == "publickey" ? "a key" : l.method == "password" ? "a password" : l.method).foregroundStyle(Look.textSoft)
                                            Text(ago(l.at)).foregroundStyle(Look.textSoft).help(Date(timeIntervalSince1970: l.at).formatted())
                                        }
                                    }
                                }
                                .font(.callout)
                            }
                            .frame(maxHeight: 340)
                        }
                    }
                    Ranking(title: "Failed Attempts by Address", list: rows(r.addresses), empty: "None", pick: copy)
                    Ranking(title: "Names They Tried", list: rows(r.users), empty: "None")
                    if r.failed > 200 { Box("What to Do About It") { Text("Attempts like these reach every server on the internet. They get nowhere if passwords are switched off for SSH and only keys are allowed (`PasswordAuthentication no`). A program such as fail2ban keeps the most persistent ones out.").font(.callout).foregroundStyle(Look.textSoft); Button("See How This Server Is Locked") { window.dashboardPage = .security } } }
                }
                AgainButton(busy: busy, action: again)
            }
        }
    }
}
func ago(_ at: Double) -> String { Date(timeIntervalSince1970: at).formatted(.relative(presentation: .named)) }
