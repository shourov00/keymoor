import AppLogic
import SwiftUI

func rate(_ v: Double) -> String { (UInt64(exactly: max(0, v).rounded()) ?? 0).bytes + "/s" }
func amount(_ v: UInt64) -> String { v >= 10000 ? v.formatted(.number.notation(.compactName)) : v.formatted() }

struct DashboardView: View {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var picks = false
    var body: some View {
        ZStack {
            if let id = window.dashboardHost, let h = app.library.host(id) { ServerPage(server: app.server(id), host: h, pick: { picks = true }).id(id) } else { start }
        }
        .sheet(isPresented: $picks) { ServerPicker { window.showDashboard($0, page: window.dashboardPage) } }
    }
    private var start: some View {
        let last = app.library.recent.compactMap { app.library.host($0.hostId) }.filter(ServerPicker.fits).prefix(6)
        let empty = Nothing(title: "See What a Server Is Doing", symbol: HomeSection.dashboard.symbol, text: "Load, memory, disks, logs, visitors and logins, read over SSH. Nothing gets installed on the server.", button: "Choose a Server…") { picks = true }
        return ZStack {
            if last.isEmpty { empty } else {
                Page {
                    empty.frame(minHeight: 260)
                    Heading("Recent")
                    Columns(least: 230) {
                        ForEach(last) { h in
                            Button { window.showDashboard(h.id) } label: {
                                HStack(spacing: 12) {
                                    HostIcon(host: h.value)
                                    VStack(alignment: .leading, spacing: 2) { Text(h.value.title).fontWeight(.semibold).lineLimit(1); Text(h.value.address).font(.callout).monospacedDigit().foregroundStyle(Look.textSoft).lineLimit(1) }
                                    Spacer(minLength: 0)
                                }
                                .padding(12).pressCard()
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
        }
        .navigationTitle("Dashboard")
    }
}

struct ServerPicker: View {
    let done: (String) -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var search = ""
    static func fits(_ h: HostEntry) -> Bool { h.value.serialDevice == nil && [nil, .ssh, .mosh].contains(h.value.settings.protocol) }
    var body: some View {
        let all = app.library.hosts.filter(Self.fits), list = all.filter { search.isEmpty || ($0.value.title + " " + $0.value.address).localizedCaseInsensitiveContains(search) }
        Panel(title: "Which Server?", width: 460, height: 480, close: "Cancel") {
            if all.isEmpty { Nothing(title: "No Hosts Yet", symbol: "server.rack", text: "Add a host that can be reached over SSH first.") } else {
                VStack(spacing: 8) {
                    FilterField(text: $search).padding(.horizontal, 20)
                    List(list) { h in
                        Button { dismiss(); done(h.id) } label: {
                            HStack(spacing: 10) { HostIcon(host: h.value, size: 28); Text(h.value.title).lineLimit(1); Spacer(); Text(h.value.address).font(.callout.monospaced()).foregroundStyle(Look.textFaint).lineLimit(1) }.contentShape(.rect)
                        }
                        .buttonStyle(.plain).alignmentGuide(.listRowSeparatorLeading) { _ in 0 }
                    }
                    .overlay { if list.isEmpty { Text("Nothing Found").foregroundStyle(Look.textFaint) } }
                }
                .padding(.top, 8)
            }
        }
    }
}

private struct ServerPage: View {
    let server: ServerWatch
    let host: HostEntry
    let pick: () -> Void
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @Environment(\.scenePhase) private var phase
    @State private var looks = false
    var body: some View {
        @Bindable var window = window
        VStack(spacing: 0) {
            PageTabs(all: DashboardPage.allCases.map { ($0, $0.title) }, chosen: $window.dashboardPage)
            if case .ended(let problem) = server.state {
                Note(problem.isEmpty ? "The connection ended." : problem, tone: .bad) { Button("Connect Again") { server.connect() } }.padding([.horizontal, .top], 20)
            }
            switch window.dashboardPage {
            case .overview: Overview(server: server)
            case .containers: ContainersPage(server: server)
            case .logs: LogPage(server: server)
            case .web: WebPage(server: server)
            case .logins: LoginPage(server: server)
            case .services: ServicesPage(server: server)
            case .security: SecurityPage(server: server)
            }
        }
        .buttonStyle(.bordered).frame(maxHeight: .infinity, alignment: .top)
        .navigationTitle(host.value.title).navigationSubtitle(status)
        .toolbar {
            BarItem { BarButton(title: "Change Server", symbol: "server.rack", press: pick) }
            BarItem { BarButton(title: "Terminal", symbol: "terminal") { window.openHost(host.id) } }
            BarItem { BarMenu(title: "More", symbol: "ellipsis") { more } }
        }
        .onAppear { look(true) }
        .onDisappear { look(false) }
        .onChange(of: phase) { look(phase != .background) }
    }
    private func look(_ on: Bool) {
        guard on != looks else { return }
        looks = on
        if on { server.look() } else { server.rest() }
    }
    private var status: String {
        let s = switch server.state {
        case .live: "Live"
        case .connecting: "Connecting…"
        case .ended: "Not connected"
        }
        return server.isRoot ? s + " · Administrator" : s
    }
    @ViewBuilder private var more: some View {
        Button("Files", systemImage: "folder") { window.openFiles(host: host.id) }
        if app.monitors.hub != nil { Button("Monitor Around the Clock", systemImage: HomeSection.monitor.symbol) { window.monitorServer(host.id) } }
        Divider()
        Button(server.isRoot ? "Stop Reading as Administrator" : "Read as Administrator", systemImage: "checkmark.shield") { app.attempt { try await server.setRoot(!server.isRoot) } }
        Button("Disconnect", systemImage: "xmark") { window.dashboardHost = nil; server.close() }
    }
}

struct AsRoot: View {
    let server: ServerWatch
    let text: String
    init(_ server: ServerWatch, _ text: String) { (self.server, self.text) = (server, text) }
    var body: some View {
        if !server.isRoot { Note(text, symbol: "checkmark.shield") { WorkButton("Read as Administrator") { try await server.setRoot(true) } } }
    }
}

/// Loads something from the server. What was there stays on the screen meanwhile.
struct Loader<Value: Sendable, Content: View>: View {
    let server: ServerWatch
    let on: AnyHashable
    let wait: String
    let root: String
    let load: () async throws -> Value
    @ViewBuilder let content: (Value, _ again: @escaping () -> Void, _ busy: Bool) -> Content
    var keep: String?
    var quick: (() async throws -> Value)?
    @State private var value: Value?
    @State private var problem = ""
    @State private var needsRoot = false
    @State private var busy = true
    @State private var turn = 0
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let value {
                if !problem.isEmpty { Note(problem, tone: .bad) }
                content(value, { turn += 1 }, busy)
            } else if needsRoot { AsRoot(server, root) } else if !problem.isEmpty {
                Nothing(title: "This Did Not Work", symbol: "exclamationmark.circle", text: problem, button: "Try Again") { turn += 1 }.frame(minHeight: 260)
            } else { Loading(wait) }
        }
        .task(id: [on, AnyHashable(turn), AnyHashable(server.isRoot)]) {
            busy = true
            defer { busy = false }
            let place = keep.map { [AnyHashable($0), on] }
            if let place, let old = server.remembered[place] as? Value { value = old }
            do {
                if value == nil, let quick {
                    let v = try await quick()
                    guard !Task.isCancelled else { return }
                    (value, problem, needsRoot) = (v, "", false)
                }
                let v = try await load()
                guard !Task.isCancelled else { return }
                (value, problem, needsRoot) = (v, "", false)
                if let place { server.remembered[place] = v }
            } catch {
                guard !Task.isCancelled else { return }
                if case CoreError.NeedsRoot = error { needsRoot = true } else { needsRoot = false }
                problem = error.userText ?? ""
            }
        }
    }
}
extension Loader {
    /// What was read the last time is shown at once, while it is read again.
    func kept(_ name: String) -> Self { var s = self; s.keep = name; return s }
    func first(_ quick: @escaping () async throws -> Value) -> Self { var s = self; s.quick = quick; return s }
}
struct AgainButton: View {
    let busy: Bool
    let action: () -> Void
    var body: some View {
        Button(action: action) { if busy { ProgressView().controlSize(.small) } else { Image(systemName: "arrow.clockwise") } }.disabled(busy).help("Read again").accessibilityLabel("Read again")
    }
}

private struct Overview: View {
    let server: ServerWatch
    @AppStorage("dashboardMinutes") private var minutes = 5
    var body: some View {
        Page {
            if let last = server.samples.last {
                if server.facts?.needsRestart == true { Note("Installed updates wait for a restart of this server.", symbol: "arrow.clockwise", tone: .warn) }
                tiles(last.sample)
                HStack {
                    Text("History").font(.headline)
                    Spacer()
                    Picker("Time", selection: $minutes) { Text("5 min").tag(5); Text("15 min").tag(15); Text("1 hour").tag(60) }.pickerStyle(.segmented).labelsHidden().fixedSize()
                }
                charts(last)
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .top, spacing: 16) { Processes(server: server, sample: last.sample).frame(minWidth: 540); about(last.sample).frame(width: 360) }
                    VStack(spacing: 16) { Processes(server: server, sample: last.sample); about(last.sample) }
                }
            } else if server.state == .connecting || server.state == .live { Loading("Reading the first numbers…") }
        }
    }
    private func tiles(_ s: Sample) -> some View {
        let memory = share(s.memory.used, s.memory.total)
        let disk = s.volumes.max { share($0.used, $0.used + $0.available) < share($1.used, $1.used + $1.available) }
        return Columns {
            Tile(name: "Processor", value: Words.percent(s.cpu.used), detail: "Load " + s.load.map { String(format: "%.2f", $0) }.joined(separator: "  "), tone: Tone(s.cpu.used, warn: 80, bad: 95), meter: Meter(share: s.cpu.used, label: "Processor", warn: 80, bad: 95))
            Tile(name: "Memory", value: Words.percent(memory), detail: "\(s.memory.used.bytes) of \(s.memory.total.bytes)", tone: Tone(memory, warn: 85, bad: 95), meter: Meter(share: memory, label: "Memory", warn: 85, bad: 95))
            if let disk {
                let full = share(disk.used, disk.used + disk.available)
                Tile(name: "Disk \(disk.mount)", value: Words.percent(full), detail: "\(disk.available.bytes) free", tone: Tone(full, warn: 80, bad: 92), meter: Meter(share: full, label: "Disk"))
            }
            Tile(name: "Network", value: rate(s.received), detail: "in, \(rate(s.sent)) out")
            Tile(name: "Running for", value: Words.duration(s.uptime), detail: "\(Words.count(Int(s.processCount), "process", "processes")), \(Words.count(Int(s.connections), "connection"))")
        }
    }
    private func charts(_ last: ServerWatch.Moment) -> some View {
        let from = last.at.addingTimeInterval(-Double(minutes) * 60)
        let all = server.samples.filter { $0.at >= from }
        // Never more points than can be told apart.
        let every = max(1, (all.count + 599) / 600)
        let seen = every == 1 ? all : all.enumerated().filter { (all.count - 1 - $0.offset) % every == 0 }.map(\.element)
        let times = seen.map(\.at)
        func line(_ name: String, _ color: Color, _ f: (Sample) -> Double) -> TimeChart.Series { .init(name: name, color: color, values: seen.map { f($0.sample) }) }
        return Columns(least: 380) {
            TimeChart(title: "Processor", times: times, series: [line("In use", Look.chart1) { $0.cpu.used }], format: Words.percent, max: 100) { i in
                let c = seen[i].sample.cpu
                return [("programs", Words.percent(c.programs)), ("system", Words.percent(c.system)), ("waiting for disks", Words.percent(c.waiting))] + (c.stolen > 0.5 ? [("taken by the host", Words.percent(c.stolen))] : [])
            }
            TimeChart(title: "Memory", times: times, series: [line("In use", Look.chart1) { Double($0.memory.used) }], format: { UInt64($0).bytes }, max: Double(last.sample.memory.total)) { i in
                let m = seen[i].sample.memory
                return [("files kept ready", m.cached.bytes)] + (m.swapTotal > 0 ? [("on disk (swap)", m.swapUsed.bytes)] : [])
            }
            TimeChart(title: "Network", times: times, series: [line("In", Look.chart1) { $0.received }, line("Out", Look.chart2) { $0.sent }], format: rate, form: .line)
            TimeChart(title: "Disks", times: times, series: [line("Read", Look.chart1) { $0.diskRead }, line("Written", Look.chart2) { $0.diskWritten }], format: rate, form: .line) { [("busy", Words.percent(seen[$0].sample.diskBusy))] }
        }
    }
    @ViewBuilder private func about(_ s: Sample) -> some View {
        VStack(spacing: 16) {
            Box("Disk Space") {
                ForEach(s.volumes, id: \.mount) { v in
                    VStack(alignment: .leading, spacing: 5) {
                        HStack { Text(v.mount).font(.callout.monospaced()).lineLimit(1).truncationMode(.middle); Spacer(); Text("\(v.available.bytes) free of \(v.total.bytes)").font(.caption).monospacedDigit().foregroundStyle(Look.textSoft).fixedSize() }
                        Meter(share: share(v.used, v.used + v.available), label: v.mount)
                        if let f = v.filesUsed, f > 80 { Text("\(Words.percent(f)) of the possible files exist").font(.caption).foregroundStyle(Look.bad) }
                    }
                    .help("\(v.device), \(v.kind)")
                }
            }
            Box("Processors") {
                LazyVGrid(columns: [.init(.adaptive(minimum: 88), spacing: 14)], spacing: 8) {
                    ForEach(Array(s.cores.prefix(128).enumerated()), id: \.offset) { i, c in
                        HStack(spacing: 6) { Meter(share: c, label: "Processor \(i + 1)", warn: 101, bad: 101); Text("\(Int(c.rounded()))").font(.caption).monospacedDigit().foregroundStyle(Look.textFaint).frame(width: 24, alignment: .trailing).accessibilityHidden(true) }
                    }
                }
            } extra: { Text("\(s.cores.count)") }
            if let f = server.facts {
                Box("About") {
                    Grid(alignment: .topLeading, horizontalSpacing: 16, verticalSpacing: Look.row) {
                        ForEach(facts(f, s), id: \.0) { k, v in GridRow { Text(k).foregroundStyle(Look.textFaint); Text(v).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) } }
                    }
                    .font(.callout)
                }
            }
        }
    }
    private func facts(_ f: ServerFacts, _ s: Sample) -> [(String, String)] {
        let v = f.virtualization
        let container = v.range(of: "docker|lxc|podman|container|openvz|wsl", options: .regularExpression) != nil
        let all: [(String, String)] = [
            ("Name", f.host), ("System", f.system), ("Kernel", "\(f.kernel) \(f.machine)"),
            ("Processor", (f.processor.isEmpty ? f.machine : f.processor) + (s.cores.count > 1 ? " × \(s.cores.count)" : "")),
            ("Runs on", v.isEmpty ? "" : (container ? "a container" : "a virtual machine") + " (\(v))"),
            ("Addresses", f.addresses.joined(separator: ", ")), ("Logged in", s.loggedIn.joined(separator: ", ")),
        ]
        return all.filter { !$0.1.isEmpty }
    }
}
private func share(_ a: UInt64, _ b: UInt64) -> Double { Double(a) / Double(max(1, b)) * 100 }

private struct Processes: View {
    let server: ServerWatch
    let sample: Sample
    @Environment(AppModel.self) private var app
    @AppStorage("dashboardByMemory") private var byMemory = false
    @State private var search = ""
    @State private var ending: (process: ServerProcess, force: Bool)?
    var body: some View {
        let shown = sample.processes
            .filter { p in search.isEmpty || "\(p.pid) \(p.name) \(p.command) \(p.user)".localizedCaseInsensitiveContains(search) }
            .sorted { byMemory || $0.cpu == $1.cpu ? $0.memory > $1.memory : $0.cpu > $1.cpu }.prefix(25)
        Box("Processes") {
            HStack { FilterField(prompt: "Filter processes", text: $search); Picker("Sort by", selection: $byMemory) { Text("Processor").tag(false); Text("Memory").tag(true) }.pickerStyle(.segmented).labelsHidden().fixedSize() }
            Grid(alignment: .trailing, horizontalSpacing: 14, verticalSpacing: Look.row) {
                GridRow { Text("Name").gridColumnAlignment(.leading); Text("User").gridColumnAlignment(.leading); Text("CPU"); Text("Memory"); Text("Running"); Color.clear.frame(width: 1, height: 1) }.font(.caption).foregroundStyle(Look.textFaint)
                ForEach(shown, id: \.pid) { p in
                    GridRow {
                        VStack(alignment: .leading, spacing: 1) { Text(p.name).lineLimit(1); Text("\(String(p.pid)) \(p.command)").font(.caption.monospaced()).foregroundStyle(Look.textFaint).lineLimit(1) }.frame(maxWidth: .infinity, alignment: .leading).help(p.command)
                        Text(p.user).lineLimit(1).foregroundStyle(Look.textSoft)
                        Text(Words.percent(p.cpu)); Text(p.memory.bytes); Text(Words.duration(p.age)).foregroundStyle(Look.textSoft)
                        Menu {
                            Button("Copy the Command", systemImage: "doc.on.doc") { Clipboard.text = p.command }
                            Divider()
                            Button("End…", systemImage: "xmark", role: .destructive) { ending = (p, false) }
                            Button("Force to End…", systemImage: "xmark.octagon", role: .destructive) { ending = (p, true) }
                        } label: { Image(systemName: "ellipsis") }
                        .menuIndicator(.hidden).buttonStyle(.borderless).fixedSize().accessibilityLabel("More for \(p.name)")
                    }
                }
            }
            .font(.callout).monospacedDigit()
            if shown.isEmpty { Text("No process matches. Only the busiest and the largest are listed.").font(.callout).foregroundStyle(Look.textFaint) }
        }
        .confirmationDialog(ending.map { "\($0.force ? "Force" : "Ask") “\($0.process.name)” to end?" } ?? "", isPresented: Binding { ending != nil } set: { if !$0 { ending = nil } }, titleVisibility: .visible) {
            if let (p, force) = ending {
                Button(force ? "Force to End" : "End", role: .destructive) { app.attempt { try await server.inspector.endProcess(pid: p.pid, force: force); app.report("Told “\(p.name)” to end") } }
            }
        } message: {
            if let (p, force) = ending { Text(force ? "Process \(String(p.pid)) stops at once and cannot save anything first." : "Process \(String(p.pid)) of \(p.user) gets the chance to save its work.") }
        }
    }
}
