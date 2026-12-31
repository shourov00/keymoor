import AppLogic
import SwiftUI

extension ContainerUse {
    var tone: Tone {
        if health == "unhealthy" || state == "dead" || state == "exited" && (exitCode ?? 0) != 0 { return .bad }
        if state == "running" { return health == "starting" ? .warn : .ok }
        return state == "restarting" || state == "paused" ? .warn : .none
    }
    var stateName: String {
        if state == "running", let health { return ["healthy": "Healthy", "unhealthy": "Unhealthy", "starting": "Health Check Starting"][health] ?? "Running" }
        return ["running": "Running", "exited": "Stopped", "paused": "Paused", "restarting": "Restarting", "created": "Not Started", "dead": "Failed", "removing": "Being Removed"][state] ?? Words.sentence(state)
    }
}
private func names(_ s: LogSource?) -> [String]? {
    switch s {
    case .container(let n): [n]
    case .containers(let n): n
    default: nil
    }
}

/// Starred containers, for each server, on this device.
private struct Pins: DynamicProperty {
    @AppStorage("pinnedContainers") private var text = "{}"
    var all: [String: [String]] { (try? JSONDecoder().decode([String: [String]].self, from: Data(text.utf8))) ?? [:] }
    func of(_ host: String) -> [String] { all[host] ?? [] }
    func flip(_ host: String, _ name: String) {
        var a = all
        let now = a[host] ?? []
        a[host] = now.contains(name) ? now.filter { $0 != name } : now + [name]
        text = (try? String(decoding: JSONEncoder().encode(a), as: UTF8.self)) ?? "{}"
    }
}

struct ContainersPage: View {
    let server: ServerWatch
    @Environment(WindowModel.self) private var window
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        let watch = server.containers
        ZStack {
            if let now = watch.now {
                if now.engine.isEmpty { Nothing(title: "No Containers Here", symbol: "shippingbox", text: "Neither Docker nor Podman is on this server.") } else { content(watch, now) }
            } else if watch.problem.isEmpty { Loading("Asking Docker about its containers…") } else {
                Nothing(title: "The Containers Could Not Be Read", symbol: "shippingbox", text: watch.problem, button: "Try Again") { watch.again() }
            }
        }
        .onAppear { watch.look() }
        .onDisappear { watch.rest() }
        .onChange(of: server.isRoot) { watch.again() }
    }
    private func content(_ watch: ContainerWatch, _ now: ContainerHost) -> some View {
        let chosen = names(window.dashboardLog)
        let detail = VStack(alignment: .leading, spacing: 12) {
            if now.closed { AsRoot(server, "This user may not ask \(now.engine == "podman" ? "Podman" : "Docker") about its containers.") }
            if !watch.problem.isEmpty { Note(watch.problem, tone: .bad) { Button("Read Again") { watch.again() } } }
            if let chosen { WatchView(server: server, watch: watch, names: chosen).id(chosen) } else { Overview(watch: watch, now: now) }
        }
        return Group {
            if size == .compact {
                VStack(alignment: .leading, spacing: 12) { ContainerMenu(server: server, now: now, chosen: chosen); detail }.padding(.horizontal, Look.side).padding(.vertical, 12)
            } else {
                HStack(alignment: .top, spacing: 16) {
                    Side(server: server, now: now, chosen: chosen).frame(width: 240)
                    detail.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                }
                .padding(.horizontal, Look.side).padding(.vertical, 14)
            }
        }
    }
}

private struct Side: View {
    let server: ServerWatch
    let now: ContainerHost
    let chosen: [String]?
    @Environment(WindowModel.self) private var window
    @State private var search = ""
    @State private var folded: Set<String> = []
    private let pins = Pins()
    var body: some View {
        let list = now.containers.filter { search.isEmpty || "\($0.name) \($0.image) \($0.project)".localizedCaseInsensitiveContains(search) }
        let pinned = list.filter { pins.of(server.id).contains($0.name) }
        let projects = Array(Set(list.map(\.project))).sorted { $0.isEmpty ? false : $1.isEmpty ? true : $0 < $1 }
        VStack(alignment: .leading, spacing: 8) {
            FilterField(prompt: "Filter containers", text: $search)
            ScrollView {
                VStack(alignment: .leading, spacing: 1) {
                    row(symbol: "square.grid.2x2", name: "All Containers", count: "\(now.containers.count)", on: chosen == nil) { window.dashboardLog = nil }
                    if !pinned.isEmpty {
                        heading("Pinned", symbol: "star.fill")
                        ForEach(pinned, id: \.id) { item($0, short: false) }
                    }
                    ForEach(projects, id: \.self) { p in
                        let of = list.filter { $0.project == p }, all = of.map(\.name)
                        let closed = folded.contains(p) && search.isEmpty
                        HStack(spacing: 4) {
                            Button { if closed { folded.remove(p) } else { folded.insert(p) } } label: {
                                HStack(spacing: 4) {
                                    Image(systemName: closed ? "chevron.right" : "chevron.down").font(.caption2.weight(.semibold)).frame(width: 10)
                                    Text(p.isEmpty ? "Without Compose" : p).lineLimit(1)
                                    Spacer(minLength: 0)
                                    Text("\(of.filter { $0.state == "running" }.count)/\(of.count)").monospacedDigit()
                                }
                                .contentShape(.rect)
                            }
                            .buttonStyle(.plain)
                            if of.count > 1 {
                                Button { window.dashboardLog = .containers(names: all) } label: { Image(systemName: "square.stack.3d.up") }.buttonStyle(.borderless)
                                    .help("Show the logs of all of them together").accessibilityLabel("Show the logs of all of \(p.isEmpty ? "these" : p) together")
                            }
                        }
                        .font(.caption.weight(.semibold)).foregroundStyle(chosen == all && all.count > 1 ? Look.accent : Look.textFaint)
                        .padding(.top, 10).padding(.horizontal, 6)
                        if !closed { ForEach(of, id: \.id) { item($0, short: !p.isEmpty) } }
                    }
                    if list.isEmpty { Text("No container matches.").font(.callout).foregroundStyle(Look.textFaint).padding(8) }
                }
                .padding(6)
            }
        }
        .padding(8).frame(maxHeight: .infinity, alignment: .top).raised()
    }
    private func heading(_ t: String, symbol: String) -> some View {
        Label(t, systemImage: symbol).font(.caption.weight(.semibold)).foregroundStyle(Look.textFaint).padding(.top, 10).padding(.horizontal, 6)
    }
    private func item(_ c: ContainerUse, short: Bool) -> some View {
        let on = chosen == [c.name], starred = pins.of(server.id).contains(c.name)
        return HStack(spacing: 8) {
            ToneDot(tone: c.tone)
            Text(short ? c.shortName : c.name).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 0)
            if let h = c.health { Image(systemName: "heart.text.square").font(.caption).foregroundStyle(h == "healthy" ? Look.ok : h == "unhealthy" ? Look.bad : Look.warn).accessibilityLabel(c.stateName) }
            Button { pins.flip(server.id, c.name) } label: { Image(systemName: starred ? "star.fill" : "star") }.buttonStyle(.borderless)
                .foregroundStyle(starred ? Look.warn : Look.textFaint).opacity(starred || on ? 1 : 0.45).accessibilityLabel(starred ? "Unpin \(c.name)" : "Pin \(c.name)")
        }
        .font(.callout).fontWeight(on ? .medium : .regular).foregroundStyle(on ? Look.accent : Look.text)
        .padding(.horizontal, 8).frame(minHeight: 28).background(on ? Look.accent.opacity(0.14) : .clear, in: .rect(cornerRadius: 6))
        .contentShape(.rect).onTapGesture { window.dashboardLog = .container(name: c.name) }
        .help("\(c.name)\n\(c.image)\n\(c.status)")
        .accessibilityElement(children: .combine).accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
    }
    private func row(symbol: String, name: String, count: String, on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 8) { Image(systemName: symbol).frame(width: 16); Text(name); Spacer(); Text(count).monospacedDigit().foregroundStyle(Look.textFaint) }
                .font(.callout.weight(on ? .medium : .regular)).foregroundStyle(on ? Look.accent : Look.text)
                .padding(.horizontal, 8).frame(minHeight: 30).background(on ? Look.accent.opacity(0.14) : .clear, in: .rect(cornerRadius: 6)).contentShape(.rect)
        }
        .buttonStyle(.plain)
    }
}

/// The sidebar does not fit on a phone.
private struct ContainerMenu: View {
    let server: ServerWatch
    let now: ContainerHost
    let chosen: [String]?
    @Environment(WindowModel.self) private var window
    var body: some View {
        Menu {
            Button("All Containers", systemImage: "square.grid.2x2") { window.dashboardLog = nil }
            ForEach(Array(Set(now.containers.map(\.project))).sorted(), id: \.self) { p in
                let of = now.containers.filter { $0.project == p }
                Section(p.isEmpty ? "Without Compose" : p) {
                    if of.count > 1 { Button("All of Them Together", systemImage: "square.stack.3d.up") { window.dashboardLog = .containers(names: of.map(\.name)) } }
                    ForEach(of, id: \.id) { c in Button(c.name) { window.dashboardLog = .container(name: c.name) } }
                }
            }
        } label: {
            HStack { Text(chosen.map { $0.count == 1 ? $0[0] : "\($0.count) containers" } ?? "All Containers").fontWeight(.semibold); Image(systemName: "chevron.up.chevron.down").font(.caption) }
        }
        .menuStyle(.button).fixedSize()
    }
}

struct Spark: View {
    let values: [Double?]
    var top: Double?
    var color = Look.chart1
    var body: some View {
        GeometryReader { g in
            let v = values.map { $0 ?? 0 }, most = max(top ?? 0, v.max() ?? 0, 1e-9)
            let points = v.enumerated().map { i, x in CGPoint(x: v.count > 1 ? g.size.width * Double(i) / Double(v.count - 1) : g.size.width, y: g.size.height - 1 - x / most * (g.size.height - 3)) }
            if points.count > 1 {
                Path { p in p.move(to: .init(x: 0, y: g.size.height)); points.forEach { p.addLine(to: $0) }; p.addLine(to: .init(x: g.size.width, y: g.size.height)); p.closeSubpath() }.fill(color.opacity(0.14))
                Path { p in p.addLines(points) }.stroke(color, style: .init(lineWidth: 1.5, lineJoin: .round))
            }
        }
        .accessibilityHidden(true)
    }
}
private func summary(_ v: [Double?]) -> (average: Double, peak: Double)? {
    let x = v.compactMap { $0 }
    return x.isEmpty ? nil : (x.reduce(0, +) / Double(x.count), x.max() ?? 0)
}
private func lastOf(_ v: [Double?]) -> Double { v.last { $0 != nil }.flatMap { $0 } ?? 0 }

private struct Overview: View {
    private enum Sort: String { case name, state, created, cpu, memory }
    let watch: ContainerWatch
    let now: ContainerHost
    @Environment(WindowModel.self) private var window
    @AppStorage("containerSort") private var sort = Sort.name
    var body: some View {
        let all = now.containers, running = all.filter { $0.state == "running" }, bad = all.filter { $0.tone == .bad }.count
        let cpu = watch.points.map { p in Optional(p.host.containers.reduce(0) { $0 + ($1.cpu ?? 0) } / Double(max(1, p.host.cpus))) }
        let memory = watch.points.map { p in Optional(Double(p.host.containers.reduce(0) { $0 + ($1.memory ?? 0) })) }
        let (c, m) = (summary(cpu), summary(memory))
        let list = all.sorted { a, b in
            switch sort {
            case .name: a.name < b.name
            case .state: a.stateName < b.stateName
            case .created: (a.created ?? 0) > (b.created ?? 0)
            case .cpu: (a.cpu ?? -1) > (b.cpu ?? -1)
            case .memory: (a.memory ?? 0) > (b.memory ?? 0)
            }
        }
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                Columns(least: 170) {
                    Tile(name: "Containers", value: "\(running.count) of \(all.count)", detail: bad > 0 ? "\(bad) \(bad == 1 ? "has" : "have") a problem" : "running", tone: bad > 0 ? .bad : .none)
                    Tile(name: now.engine == "podman" ? "Podman" : "Docker", value: now.version.isEmpty ? "–" : now.version, detail: "\(Words.count(Int(now.cpus), "processor")), \(now.memory.bytes)")
                    SparkTile(name: "Processor", value: Words.percent(lastOf(cpu)), detail: c.map { "average \(Words.percent($0.average)), peak \(Words.percent($0.peak))" } ?? "of the whole server", values: cpu, top: 5, color: Look.chart1)
                    SparkTile(name: "Memory", value: UInt64(lastOf(memory)).bytes, detail: m.map { "average \(UInt64($0.average).bytes), peak \(UInt64($0.peak).bytes)" } ?? "of \(now.memory.bytes)", values: memory, top: nil, color: Look.chart3)
                }
                Box("Containers") {
                    Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: Look.row) {
                        GridRow { Text("Name"); Text("State"); Text("Created"); Text("Processor"); Text("Memory") }.font(.caption).foregroundStyle(Look.textFaint)
                        ForEach(list, id: \.id) { x in
                            let h = watch.history([x.name])
                            GridRow {
                                HStack(spacing: 10) {
                                    ToneDot(tone: x.tone)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(x.name).fontWeight(.semibold).lineLimit(1)
                                        Text((x.project.isEmpty ? "" : x.project + ", ") + x.image).font(.caption).foregroundStyle(Look.textFaint).lineLimit(1)
                                    }
                                }
                                VStack(alignment: .leading, spacing: 2) { Chip(x.stateName, tone: x.tone); Text(x.status).font(.caption).foregroundStyle(Look.textFaint).lineLimit(1) }
                                Text(x.created.map { Date(timeIntervalSince1970: $0).formatted(.relative(presentation: .named)) } ?? "").font(.callout).foregroundStyle(Look.textSoft)
                                use(h.cpu, top: 5, Look.chart1, x.cpu.map(Words.percent) ?? "–")
                                use(h.memory, top: x.memoryLimit.map(Double.init), Look.chart3, x.memory?.bytes ?? "–")
                            }
                            .contentShape(.rect).onTapGesture { window.dashboardLog = .container(name: x.name) }
                        }
                    }
                } extra: {
                    Picker("Sort by", selection: $sort) { Text("Name").tag(Sort.name); Text("State").tag(Sort.state); Text("Newest").tag(Sort.created); Text("Processor").tag(Sort.cpu); Text("Memory").tag(Sort.memory) }.labelsHidden().fixedSize()
                }
            }
        }
    }
    private func use(_ v: [Double?], top: Double?, _ color: Color, _ text: String) -> some View {
        HStack(spacing: 8) { Spark(values: v, top: top, color: color).frame(width: 80, height: 22); Text(text).font(.callout).monospacedDigit().lineLimit(1) }
    }
}
private struct SparkTile: View {
    let name: String
    let value: String
    let detail: String
    let values: [Double?]
    let top: Double?
    let color: Color
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(name).font(.callout).foregroundStyle(Look.textSoft).lineLimit(1)
            Text(value).font(.title2.weight(.semibold)).monospacedDigit().lineLimit(1).minimumScaleFactor(0.6)
            Spark(values: values, top: top, color: color).frame(height: 30)
            Text(detail).font(.caption).foregroundStyle(Look.textFaint).monospacedDigit().lineLimit(1).minimumScaleFactor(0.8)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .topLeading).raised()
        .accessibilityElement(children: .combine)
    }
}

private struct WatchView: View {
    let server: ServerWatch
    let watch: ContainerWatch
    let names: [String]
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var asks: PowerAction?
    private let pins = Pins()
    var body: some View {
        let now = watch.now
        let list = names.compactMap { n in now?.containers.first { $0.name == n } }
        let one = names.count == 1 ? list.first : nil
        let projects = Set(list.map(\.project))
        let project = projects.count == 1 ? projects.first ?? "" : ""
        let h = watch.history(names)
        let limit = one?.memoryLimit ?? now?.memory ?? 0
        let running = list.contains { $0.state == "running" }
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 10) {
                    if let one {
                        let starred = pins.of(server.id).contains(one.name)
                        Button { pins.flip(server.id, one.name) } label: { Image(systemName: starred ? "star.fill" : "star") }.buttonStyle(.borderless).foregroundStyle(starred ? Look.warn : Look.textFaint).accessibilityLabel(starred ? "Unpin" : "Pin")
                        Text(one.name).font(.title3.weight(.semibold)).lineLimit(1)
                        Chip(one.stateName, tone: one.tone)
                    } else {
                        Image(systemName: "square.stack.3d.up").foregroundStyle(Look.textSoft)
                        Text(project.isEmpty ? "\(list.count) containers" : "All of \(project)").font(.title3.weight(.semibold)).lineLimit(1)
                        Chip("\(list.filter { $0.state == "running" }.count) of \(list.count) running")
                    }
                    Spacer(minLength: 0)
                    if running {
                        Button("Restart", systemImage: "arrow.clockwise") { asks = .restart }
                        Button { asks = .stop } label: { Image(systemName: "stop.fill") }.help("Stop").accessibilityLabel("Stop")
                    } else { Button("Start", systemImage: "play.fill") { act(.start) } }
                }
                if let one {
                    HStack(spacing: 12) {
                        Chip(one.image)
                        Text(one.status)
                        if let c = one.created { Text("Created \(Date(timeIntervalSince1970: c).formatted(.relative(presentation: .named)))") }
                        if !one.ports.isEmpty { Text(one.ports).font(.caption.monospaced()).lineLimit(1).truncationMode(.middle) }
                    }
                    .font(.callout).foregroundStyle(Look.textSoft)
                } else {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) { ForEach(list, id: \.id) { c in Button { window.dashboardLog = .container(name: c.name) } label: { HStack(spacing: 6) { ToneDot(tone: c.tone); Text(c.shortName) } }.buttonStyle(.bordered).controlSize(.small) } }
                    }
                }
                Columns(least: 150) {
                    card("Network", "arrow.up.arrow.down", ["↓ \(rate(lastOf(h.received)))", "↑ \(rate(lastOf(h.sent)))"])
                    card("Disk", "internaldrive", ["read \(rate(lastOf(h.read)))", "written \(rate(lastOf(h.written)))"])
                    spark("Processor", Words.percent(lastOf(h.cpu)), "of \(Words.count(Int(now?.cpus ?? 1), "processor"))", h.cpu, 5, Look.chart1)
                    spark("Memory", UInt64(lastOf(h.memory)).bytes, "of \(limit.bytes)", h.memory, Double(limit), Look.chart3)
                }
            }
            .padding(14).raised()
            .confirmationDialog(asks.map { "\($0 == .stop ? "Stop" : "Restart") \(one?.name ?? "all \(list.count) containers")?" } ?? "", isPresented: Binding { asks != nil } set: { if !$0 { asks = nil } }, titleVisibility: .visible) {
                if let a = asks { Button(a == .stop ? "Stop" : "Restart", role: a == .stop ? .destructive : nil) { act(a) } }
            } message: { Text(asks == .stop ? "Whoever uses it now is cut off." : "It is away for a moment.") }
            ContainerLog(server: server, source: names.count == 1 ? .container(name: names[0]) : .containers(names: names), list: list).id("\(names) \(server.isRoot)")
        }
    }
    private func card(_ name: String, _ symbol: String, _ lines: [String]) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Label(name, systemImage: symbol).font(.caption).foregroundStyle(Look.textSoft)
            ForEach(lines, id: \.self) { Text($0).font(.callout).monospacedDigit() }
        }
        .padding(10).frame(maxWidth: .infinity, minHeight: 72, alignment: .topLeading).background(Look.field, in: .rect(cornerRadius: Look.Radius.medium))
    }
    private func spark(_ name: String, _ value: String, _ of: String, _ v: [Double?], _ top: Double, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(name).font(.caption).foregroundStyle(Look.textSoft)
            HStack(alignment: .firstTextBaseline, spacing: 4) { Text(value).font(.callout.weight(.semibold)).monospacedDigit(); Text(of).font(.caption).foregroundStyle(Look.textFaint).lineLimit(1) }
            Spark(values: v, top: top, color: color).frame(height: 22)
        }
        .padding(10).frame(maxWidth: .infinity, minHeight: 72, alignment: .topLeading).background(Look.field, in: .rect(cornerRadius: Look.Radius.medium))
    }
    private func act(_ a: PowerAction) {
        let list = names
        app.attempt {
            defer { watch.again() }
            for n in list { try await server.inspector.changeContainer(id: n, action: a) }
            app.report("\(list.count == 1 ? list[0] : "The containers") \(a == .start ? "started" : a == .stop ? "stopped" : "restarted")")
        }
    }
}

private let levels: [(LogLevel, String, Tone)] = [(.error, "Errors", .bad), (.warning, "Warnings", .warn), (.info, "Information", .ok), (.debug, "Debugging", .none)]
private func colorOf(_ name: String) -> Color {
    let order = [4, 5, 3, 1, 2, 0, 6]
    return Look.tags[order[Int(name.unicodeScalars.reduce(UInt32(7)) { $0 &* 31 &+ $1.value } % UInt32(order.count))]].color
}

private struct ContainerLog: View {
    let server: ServerWatch
    let source: LogSource
    let list: [ContainerUse]
    @Environment(AppModel.self) private var app
    @State private var reader: LogReader?
    @State private var text = ""
    @State private var hidden: Set<String> = []
    @State private var searching = false
    @State private var follows = true
    @State private var lastTop: Double?
    @State private var file: TextFile?
    @AppStorage("containerLogWraps") private var wraps = true
    @AppStorage("containerLogDates") private var dates = true
    @FocusState private var typing: Bool
    private struct Spot: Equatable { let top, below: Double }
    private var merged: Bool { if case .containers = source { true } else { false } }

    var body: some View {
        let all = reader?.search?.lines ?? reader?.lines ?? []
        let q = text.trimmingCharacters(in: .whitespaces)
        let shown = all.filter { l in
            !hidden.contains(key(l.line.level)) && !hidden.contains("stream:\(l.line.stream == .err ? "err" : "out")") && !(l.line.container.map { hidden.contains("in:" + $0) } ?? false)
                && (q.isEmpty || l.line.text.range(of: q, options: .caseInsensitive) != nil)
        }
        var counts: [String: Int] = [:]
        for l in all { counts[key(l.line.level), default: 0] += 1; counts["stream:\(l.line.stream == .err ? "err" : "out")", default: 0] += 1 }
        return VStack(alignment: .leading, spacing: 8) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) { field.frame(minWidth: 220); filters(counts); tools(shown) }
                VStack(alignment: .leading, spacing: 8) { HStack { field; tools(shown) }; ScrollView(.horizontal, showsIndicators: false) { filters(counts) } }
            }
            if merged {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) { ForEach(list, id: \.id) { c in toggle("in:" + c.name) { HStack(spacing: 6) { RoundedRectangle(cornerRadius: 2).fill(colorOf(c.name)).frame(width: 8, height: 8); Text(c.shortName) } } } }
                }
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
        .background {
            // Shortcuts as in other log readers.
            Button("Find") { typing = true }.keyboardShortcut("f", modifiers: .command).hidden()
            Button("Clear") { reader?.clear() }.keyboardShortcut("l", modifiers: [.command, .shift]).hidden()
        }
        .fileExporter(isPresented: Binding { file != nil } set: { if !$0 { file = nil } }, document: file, contentType: .plainText, defaultFilename: list.map(\.name).joined(separator: "+").replacingOccurrences(of: "[^A-Za-z0-9.+-]+", with: "_", options: .regularExpression) + ".log") { if case .failure(let e) = $0 { app.report(e) } }
    }
    private func key(_ l: LogLevel) -> String {
        switch l {
        case .error: "error"
        case .warning: "warning"
        case .info: "info"
        case .debug: "debug"
        }
    }
    private var field: some View {
        FilterField(prompt: "Filter (⌘F), or press Return to search the whole log", text: $text) { search() }.focused($typing).onChange(of: text) { if text.isEmpty { reader?.backToLive() } }
    }
    private func toggle(_ k: String, @ViewBuilder label: () -> some View) -> some View {
        let on = !hidden.contains(k)
        return Button { if on { hidden.insert(k) } else { hidden.remove(k) } } label: { label() }
            .buttonStyle(.bordered).controlSize(.small).opacity(on ? 1 : 0.5).accessibilityAddTraits(on ? .isSelected : [])
    }
    private func filters(_ counts: [String: Int]) -> some View {
        HStack(spacing: 4) {
            ForEach(levels, id: \.1) { l, name, tone in
                let k = key(l)
                toggle(k) { HStack(spacing: 5) { Circle().fill(tone == .none ? Look.lineStrong : tone.ink).frame(width: 7, height: 7); Text(name); Text("\(counts[k] ?? 0)").foregroundStyle(Look.textFaint).monospacedDigit() } }
            }
            if (counts["stream:err"] ?? 0) > 0 {
                toggle("stream:out") { Text("Output") }
                toggle("stream:err") { Text("Error Output") }
            }
        }
    }
    private func asText(_ shown: [LogReader.Line]) -> String {
        shown.map { l in [l.line.at.map { Date(timeIntervalSince1970: $0).ISO8601Format() }, merged ? l.line.container : nil, l.line.text].compactMap { $0 }.joined(separator: " ") + "\n" }.joined()
    }
    private func tools(_ shown: [LogReader.Line]) -> some View {
        HStack(spacing: 6) {
            let paused = reader?.isPaused == true
            Button { reader?.isPaused.toggle() } label: { Image(systemName: paused ? "play.fill" : "pause.fill") }.disabled(reader?.search != nil).help(paused ? "Go on" : "Pause").accessibilityLabel(paused ? "Go on" : "Pause")
            Menu {
                Button("Search the Whole Log", systemImage: "doc.text.magnifyingglass") { search() }.disabled(text.trimmingCharacters(in: .whitespaces).isEmpty)
                Button("Clear the Screen", systemImage: "eraser") { reader?.clear() }
                Divider()
                Toggle("Wrap Long Lines", systemImage: "text.word.spacing", isOn: $wraps)
                Toggle("Show the Date", systemImage: "calendar", isOn: $dates)
                Divider()
                Button("Copy What Is Shown", systemImage: "doc.on.doc") { Clipboard.text = asText(shown); app.report("Copied \(Words.count(shown.count, "line"))") }.disabled(shown.isEmpty)
                Button("Save What Is Shown…", systemImage: "square.and.arrow.down") { file = TextFile(asText(shown)) }.disabled(shown.isEmpty)
            } label: { Dots() }
            .iconMenu().accessibilityLabel("More")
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
    private func lines(_ shown: [LogReader.Line], _ empty: Bool) -> some View {
        let mark = reader?.search?.text ?? text.trimmingCharacters(in: .whitespaces)
        let short = Dictionary(list.map { ($0.name, $0.shortName) }, uniquingKeysWith: { a, _ in a })
        return ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(shown) { l in CLine(line: l.line, mark: mark, merged: merged, short: l.line.container.flatMap { short[$0] } ?? l.line.container ?? "", wraps: wraps, dates: dates) }
                    Color.clear.frame(height: 1).id("end")
                }
                .padding(.vertical, 6)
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
        .frame(maxWidth: .infinity, maxHeight: .infinity).frame(minHeight: 320)
        .background(Look.field, in: .rect(cornerRadius: Look.Radius.medium)).clipShape(.rect(cornerRadius: Look.Radius.medium))
        .overlay { RoundedRectangle(cornerRadius: Look.Radius.medium).strokeBorder(Look.line).allowsHitTesting(false) }
        .accessibilityLabel("Lines")
    }
}

/// These say again what the dot and the time already say.
private let said: Set<String> = ["level", "lvl", "severity", "time", "ts", "timestamp", "@timestamp", "t"]

private struct CLine: View {
    let line: LogLine
    let mark: String
    let merged: Bool
    let short: String
    let wraps: Bool
    let dates: Bool
    @State private var open = false
    var body: some View {
        let tone: Tone = line.level == .error ? .bad : line.level == .warning ? .warn : line.level == .info ? .ok : .none
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Text(line.at.map { Date(timeIntervalSince1970: $0).formatted(dates ? .dateTime.year().month(.twoDigits).day(.twoDigits).hour().minute().second() : .dateTime.hour().minute().second()) } ?? "")
                    .foregroundStyle(Look.info).fixedSize()
                Circle().fill(tone == .none ? .clear : tone.ink).overlay { if tone == .none { Circle().strokeBorder(Look.lineStrong) } }.frame(width: 7, height: 7).alignmentGuide(.firstTextBaseline) { $0[.bottom] - 1 }
                    .accessibilityLabel(levels.first { $0.0 == line.level }?.1 ?? "")
                if merged, line.container != nil { Text(short).fontWeight(.semibold).foregroundStyle(colorOf(line.container ?? "")).lineLimit(1).frame(width: 96, alignment: .leading) }
                Text(content).lineLimit(wraps || open ? nil : 1).frame(maxWidth: .infinity, alignment: .leading).foregroundStyle(line.level == .debug ? Look.textFaint : Look.text)
            }
            if open {
                Text(pretty ?? line.text).textSelection(.enabled).padding(10).frame(maxWidth: .infinity, alignment: .leading).background(Look.field, in: .rect(cornerRadius: 6))
                HStack(spacing: 10) {
                    Button("Copy the Line", systemImage: "doc.on.doc") { Clipboard.text = line.text }.controlSize(.small)
                    if let at = line.at { Text(Date(timeIntervalSince1970: at).ISO8601Format()).foregroundStyle(Look.textFaint) }
                    if let c = line.container { Text(c + (line.stream.map { $0 == .err ? ", error output" : ", standard output" } ?? "")).foregroundStyle(Look.textFaint) }
                }
                .font(.caption)
            }
        }
        .font(.callout.monospaced()).padding(.vertical, 2).padding(.horizontal, 10)
        .background(open ? Look.hover : tone == .bad ? Look.badSoft.opacity(0.5) : .clear)
        .overlay(alignment: .leading) { if tone == .bad || tone == .warn { Rectangle().fill(tone.ink).frame(width: 3) } }
        .contentShape(.rect).onTapGesture { open.toggle() }
        .contextMenu { Button("Copy This Line", systemImage: "doc.on.doc") { Clipboard.text = line.text } }
    }
    private var content: AttributedString {
        var out = AttributedString()
        func add(_ s: String, _ color: Color? = nil) {
            var a = AttributedString(s)
            if let color { a.foregroundColor = color }
            if !mark.isEmpty {
                var from = a.startIndex
                while from < a.endIndex, let r = a[from...].range(of: mark, options: .caseInsensitive) {
                    a[r].backgroundColor = Look.warnSoft
                    from = r.upperBound
                }
            }
            out += a
        }
        if line.stream == .err { add("err ", Look.bad) }
        guard !line.fields.isEmpty else { add(line.text); return out }
        let message = line.fields.first { $0.key == "msg" || $0.key == "message" }
        if let message { add(message.value + "  ") }
        for f in line.fields where f.key != message?.key && !(said.contains(f.key) && (f.key.hasPrefix("l") || f.key == "severity" || line.at != nil)) {
            add(f.key + "=", Look.textFaint)
            add(f.text ? "\"\(f.value)\"" : f.value, f.text ? Look.tags[3].color : Look.tags[1].color)
            add("  ")
        }
        return out
    }
    private var pretty: String? {
        guard let at = line.text.firstIndex(where: { $0 == "{" || $0 == "[" }), let o = try? JSONSerialization.jsonObject(with: Data(line.text[at...].utf8)),
            let d = try? JSONSerialization.data(withJSONObject: o, options: [.prettyPrinted, .withoutEscapingSlashes])
        else { return nil }
        return line.text[..<at] + String(decoding: d, as: UTF8.self)
    }
}
