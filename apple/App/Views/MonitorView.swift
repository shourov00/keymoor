import AppLogic
import SwiftUI

extension Tone {
    init(_ t: Monitor.Tone) { self = t == .ok ? .ok : t == .warn ? .warn : t == .bad ? .bad : .none }
}
struct MonitorDraft: Identifiable {
    let id = UUID()
    var monitor: Int?
    var config: MonitorConfig
}

struct MonitorView: View {
    private enum Part { case monitors, notifications, status }
    @Environment(AppModel.self) private var app
    @State private var part = Part.monitors
    @State private var draft: MonitorDraft?
    @State private var picks = false
    var body: some View {
        @Bindable var m = app.monitors
        ZStack {
            if m.hub == nil { HubConnection() } else {
                VStack(spacing: 0) {
                    HubBar { picks = true }
                    PageTabs(all: [(.monitors, "Monitors"), (.notifications, "Notifications")] + (m.statusAddress == nil ? [] : [(.status, "Status Page")]), chosen: $part)
                    Page {
                        if let p = m.problem { Note("\(p.localizedDescription) What you see may be old; the hub itself goes on watching if it runs.", tone: .bad) { WorkButton("Try Again") { await m.tryAgain() } } }
                        switch part {
                        case .monitors: list
                        case .notifications: NotificationSettings()
                        case .status: StatusPageSettings()
                        }
                    }
                    .id(m.id)
                }
            }
        }
        .buttonStyle(.bordered)
        .navigationTitle("Monitor")
        .toolbar { if m.hub != nil, part == .monitors, m.list?.isEmpty == false { BarItem { add } } }
        .navigationDestination(item: $m.open) { id in
            if let one = m.list?.first(where: { $0.id == id }) { MonitorDetail(m: one, edit: { draft = .init(monitor: one.id, config: one.config) }).toolbarTitleDisplayMode(.inline).onPage() } else { Loading("Asking the hub…") }
        }
        .onAppear { app.monitors.look() }.onDisappear { app.monitors.rest() }
        .onChange(of: m.id) { if part == .status { part = .monitors } }
        .sheet(item: $draft) { MonitorEditor(draft: $0) }
        .confirmationDialog("Delete “\(m.deleting?.config.name ?? "")”?", isPresented: Binding { m.deleting != nil } set: { if !$0 { m.deleting = nil } }, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { if let d = m.deleting { erase(d) } }
        } message: { Text(m.deleting.flatMap(host) == nil ? "Its history is deleted too. This cannot be undone." : "Its history is deleted, and the script is removed from the server over SSH.") }
        .sheet(isPresented: Binding { m.settingUp != nil } set: { if !$0 { m.settingUp = nil } }) { if let h = m.settingUp { WatchServerView(host: h) } }
        .sheet(isPresented: Binding { m.installing != nil } set: { if !$0 { m.installing = nil } }, onDismiss: { app.hubs.endAdding() }) { if let h = m.installing { HubInstall(host: h) } }
        // One sheet after the other.
        .sheet(isPresented: $picks) { ServerPicker { h in Task { try? await Task.sleep(for: .milliseconds(500)); app.hubs.watch(h) } } }
    }
    private func host(_ m: Monitor) -> String? { m.config.kind == .server ? m.config.host.flatMap { app.library.host($0)?.id } : nil }
    private func erase(_ d: Monitor) {
        app.attempt {
            try await app.monitors.remove(d)
            guard let h = host(d) else { return }
            do { try await app.monitors.forget(host: h) } catch {
                app.report("The script is still on \(d.config.name), but nobody listens to it. To remove it, delete ~/.config/hub-agent there and its line in “crontab -e”.")
            }
        }
    }
    private var add: some View {
        BarMenu(title: "New Monitor", symbol: "plus", isMain: true) {
            ForEach(MonitorKind.allCases.filter { $0 != .server }, id: \.self) { k in Button(k.title, systemImage: k.symbol) { draft = .init(config: .init(k)) } }
            Divider()
            Button("Server: Load, Memory, Disks…", systemImage: MonitorKind.server.symbol) { picks = true }
        }
        .accessibilityIdentifier("new-monitor")
    }
    private func purpose(_ k: MonitorKind) -> String {
        switch k {
        case .server: "Load, memory, disks and logins of one of your hosts"
        case .web: "Whether a page answers, and its certificate"
        case .port: "Whether a service accepts connections"
        case .ping: "Whether a machine can be reached"
        case .dns: "Whether a name leads to the right address"
        case .heartbeat: "Whether a backup or job ran on time"
        }
    }
    @ViewBuilder private var list: some View {
        if let all = app.monitors.list {
            if all.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("What should the hub watch?").font(.title3.weight(.semibold))
                    Text("It checks around the clock and sends a message when something goes down, also while this app is closed.").foregroundStyle(Look.textSoft)
                }
                Cards(least: 260) {
                    ForEach([MonitorKind.server] + MonitorKind.allCases.filter { $0 != .server }, id: \.self) { k in
                        Button { if k == .server { picks = true } else { draft = .init(config: .init(k)) } } label: {
                            HStack(spacing: 12) {
                                KindMark(symbol: k.symbol, tone: .ok)
                                VStack(alignment: .leading, spacing: 2) { Text(k.title).fontWeight(.semibold); Text(purpose(k)).font(.callout).foregroundStyle(Look.textSoft).lineLimit(2, reservesSpace: true) }
                                Spacer(minLength: 0)
                            }
                            .padding(12).pressCard()
                        }
                        .buttonStyle(.plain).accessibilityIdentifier("watch-\(k.rawValue)")
                    }
                }
                Hint("The hub has to know what to check, so these addresses are not encrypted like your vault.")
            } else {
                Verdict(all: all)
                if let c = app.monitors.channels, !c.contains(where: \.on) {
                    Note("Nobody is told when something goes down while this app is closed.", symbol: "bell.slash", tone: .warn) { Button("Set Up") { part = .notifications } }
                }
                VStack(spacing: 8) { ForEach(all) { m in MonitorRow(m: m) { draft = .init(monitor: m.id, config: m.config) } } }
            }
        } else if app.monitors.problem == nil { Loading("Asking the hub…") }
    }
}

private struct HubBar: View {
    let add: () -> Void
    @Environment(AppModel.self) private var app
    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(app.hubs.connected) { m in
                    let on = m === app.hubs.current
                    Button { app.hubs.choose(m) } label: {
                        HStack(spacing: 8) { ToneDot(tone: Tone(m.tone)); Text(m.title).fontWeight(on ? .semibold : .regular).foregroundStyle(on ? Look.text : Look.textSoft).lineLimit(1) }
                            .padding(.horizontal, 12).frame(minHeight: 30).background(on ? AnyShapeStyle(Look.hover) : AnyShapeStyle(.clear), in: .capsule).contentShape(.capsule)
                    }
                    .buttonStyle(.plain).accessibilityAddTraits(on ? .isSelected : []).accessibilityIdentifier("hub-\(m.title)")
                }
                Button("Add Server…", systemImage: "plus", action: add).accessibilityIdentifier("add-monitor-server")
            }
            .padding(.horizontal, Look.side)
        }
        .padding(.top, 10)
    }
}

private struct Verdict: View {
    let all: [Monitor]
    var body: some View {
        let down = all.filter { $0.state == .down }, odd = all.filter { $0.tone == .warn }, watched = all.filter { $0.state != .paused }.count
        let tone: Tone = !down.isEmpty ? .bad : !odd.isEmpty ? .warn : watched > 0 ? .ok : .none
        let title = down.count == 1 ? "\(down[0].config.name) is down" : !down.isEmpty ? "\(down.count) of \(all.count) are down" : odd.count == 1 ? "\(odd[0].config.name) needs a look" : !odd.isEmpty ? "\(odd.count) need a look" : watched > 0 ? "Everything is up" : "Everything is paused"
        let text = down.count > 1 ? down.map(\.config.name).joined(separator: ", ") : down.count == 1 ? Words.sentence(down[0].reason) : odd.first?.status() ?? "\(Words.count(watched, "thing")) watched"
        Sign(tone: tone, title: title, text: text)
    }
}
struct Sign: View {
    let tone: Tone
    let title: String
    let text: String
    var beats: [Beat]?
    var symbol: String?
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        let line = size == .compact ? AnyLayout(VStackLayout(alignment: .leading, spacing: 14)) : AnyLayout(HStackLayout(spacing: 14))
        line {
            HStack(spacing: 14) {
                Image(systemName: symbol ?? (tone == .ok ? "checkmark" : tone == .none ? "pause.fill" : tone == .warn ? "exclamationmark" : "xmark")).font(.system(size: 17, weight: .bold)).foregroundStyle(Look.window).frame(width: 38, height: 38).background(tone == .none ? Look.lineStrong : tone.ink, in: .circle).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) { Text(title).font(.headline); Text(text).font(.callout).foregroundStyle(Look.textSoft).fixedSize(horizontal: false, vertical: true) }
                Spacer(minLength: 0)
            }
            if let beats { Beats(bars: Beats.of(beats, 60), label: "The last checks", height: 30).frame(minWidth: 120, maxWidth: 420) }
        }
        .padding(16).background(tone.soft, in: .rect(cornerRadius: Look.Radius.large))
    }
}

private struct MonitorRow: View {
    let m: Monitor
    let edit: () -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        let quiet = m.state == .up && m.troubles.isEmpty
        Button { app.monitors.open = m.id } label: {
            HStack(spacing: 14) {
                KindMark(symbol: m.config.kind.symbol, tone: Tone(m.tone))
                VStack(alignment: .leading, spacing: 2) {
                    Text(m.config.name).fontWeight(.medium).lineLimit(1)
                    Text(quiet ? m.config.target.isEmpty ? m.facts?.system ?? m.config.kind.title : m.config.target : m.state == .down ? Words.sentence(m.reason) : m.status()).font(.caption).foregroundStyle(quiet || Tone(m.tone) == .none ? Look.textFaint : Tone(m.tone).ink).lineLimit(1)
                }
                .frame(minWidth: 140, maxWidth: .infinity, alignment: .leading)
                if size != .compact { Beats(bars: Beats.of(m.beats, 40), label: "\(m.beats.filter { $0.result == .up }.count) of the last \(m.beats.count) were fine").frame(minWidth: 60, maxWidth: 260) }
                number(m.config.kind == .server ? m.sample.map { Words.percent($0.cpu.used) } : m.state == .down ? nil : m.lastAnswer.map(Words.milliseconds), m.config.kind == .server ? "processor" : m.config.kind == .heartbeat ? "" : "answer")
                if size != .compact { number(m.day.map { Words.uptime($0) }, "24 hours") }
            }
            .padding(14).pressCard()
        }
        .buttonStyle(.plain).contextMenu { MonitorMenu(m: m, edit: edit) }.accessibilityIdentifier("monitor-\(m.config.name)")
    }
    private func number(_ v: String?, _ name: String) -> some View {
        VStack(alignment: .trailing, spacing: 1) { Text(v ?? "–").monospacedDigit(); Text(name).font(.caption2).foregroundStyle(Look.textFaint) }.frame(width: 70, alignment: .trailing)
    }
}

private struct MonitorMenu: View {
    let m: Monitor
    let edit: () -> Void
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    var body: some View {
        let now = Date(), hub: Monitors = app.monitors
        if !m.config.kind.calls { Button("Check Now", systemImage: "arrow.clockwise") { app.attempt { try await hub.check(m.id) } }.disabled(m.config.paused) }
        if m.config.kind == .web, let u = m.config.url.flatMap(URL.init(string:)) { Link(destination: u) { Label("Open the Website", systemImage: "globe") } }
        if let h = m.config.host, m.config.kind == .server, app.library.host(h) != nil {
            Button("Dashboard", systemImage: HomeSection.dashboard.symbol) { window.showDashboard(h) }
            Button("Install the Script Again…", systemImage: "wrench.and.screwdriver") { hub.settingUp = h }
        }
        Button(m.config.paused ? "Go On Watching" : "Pause", systemImage: m.config.paused ? "play" : "pause") { put { $0.paused.toggle() } }
        Button("Edit…", systemImage: "pencil", action: edit)
        Divider()
        if Double(m.config.quietUntil) > now.timeIntervalSince1970 { Button("Send Messages Again", systemImage: "bell") { put { $0.quietUntil = 0 } } } else {
            Menu("No Messages for", systemImage: "bell.slash") {
                Button("One Hour") { put { $0.quietUntil = Int(now.timeIntervalSince1970) + 3600 } }
                Button("Until Tomorrow at 8") {
                    let c = Calendar.current
                    if let t = c.date(byAdding: .day, value: 1, to: now).flatMap({ c.date(bySettingHour: 8, minute: 0, second: 0, of: $0) }) { put { $0.quietUntil = Int(t.timeIntervalSince1970) } }
                }
            }
        }
        Divider()
        Button("Delete…", systemImage: "trash", role: .destructive) { hub.deleting = m }
    }
    private func put(_ f: (inout MonitorConfig) -> Void) {
        var c = m.config
        f(&c)
        app.attempt { [c] in try await app.monitors.save(c, id: m.id) }
    }
}

private struct MonitorDetail: View {
    let m: Monitor
    let edit: () -> Void
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @AppStorage("monitorHours") private var hours = 24
    @Environment(\.horizontalSizeClass) private var size
    @State private var h: MonitorHistory?
    private struct Turn: Hashable { let hours: Int; let newest: Date?; let state: String }
    var body: some View {
        let host = m.config.kind == .server ? m.config.host.flatMap { app.library.host($0) } : nil
        ZStack {
            Page {
                Sign(tone: Tone(m.tone), title: !m.troubles.isEmpty && m.state == .up ? "Up, but needs a look" : m.status(), text: explanation, beats: m.beats)
                if m.config.kind == .heartbeat { CallHere(m: m) }
                if m.config.kind == .server, m.state == .waiting, host == nil { Note("The host this monitor belongs to is not in this vault any more.", symbol: "questionmark.circle") }
                tiles
                Box("Last 90 Days") { Beats(bars: days, label: "Up \(Words.uptime(h?.uptime.quarter)) of the last 90 days", height: 34) } extra: { Text("\(Words.uptime(h?.uptime.quarter)) up") }
                if m.config.kind != .heartbeat {
                    let line = size == .compact ? AnyLayout(VStackLayout(alignment: .leading, spacing: 10)) : AnyLayout(HStackLayout())
                    line {
                        Text("History").font(.headline).frame(maxWidth: .infinity, alignment: .leading)
                        Picker("Time", selection: $hours) { Text("3 h").tag(3); Text("24 h").tag(24); Text("7 days").tag(168); Text("30 days").tag(720); Text("1 year").tag(8760) }.pickerStyle(.segmented).labelsHidden().fixedSize()
                    }
                }
                if let h { charts(h) } else { Loading("Reading the history…") }
                if m.config.kind == .server, m.config.containers == true { containers }
                if m.config.kind == .server { WatchedSecurity(m: m, host: host?.id) }
                if let h { incidents(h) }
            }
        }
        .buttonStyle(.bordered)
        .navigationTitle(m.config.name).navigationSubtitle(m.config.target.isEmpty ? m.config.kind.title : m.config.target)
        .toolbar {
            if !m.config.kind.calls { ToolbarItem { Button("Check Now", systemImage: "arrow.clockwise") { app.attempt { try await app.monitors.check(m.id) } }.disabled(m.config.paused) } }
            if let host { ToolbarItem { Button("Dashboard", systemImage: HomeSection.dashboard.symbol) { window.showDashboard(host.id) } } }
            ToolbarItem(placement: .primaryAction) { Menu("More", systemImage: "ellipsis") { MonitorMenu(m: m, edit: edit) }.menuIndicator(.hidden) }
        }
        // Long spans hardly change; the short ones follow every check.
        .task(id: Turn(hours: hours, newest: hours > 24 ? nil : m.beats.last?.at, state: "\(m.state) \(m.troubles.count)")) {
            do { let v = try await app.monitors.history(m.id, hours: hours); if !Task.isCancelled { h = v } } catch { if !Task.isCancelled { app.report(error) } }
        }
    }
    private var explanation: String {
        let every = Words.every(m.config.every)
        let t = switch m.state {
        case .down, .unsure: Words.sentence(m.reason) + "."
        case .paused: "Nothing is checked, and nobody is told."
        default:
            if !m.troubles.isEmpty { m.troubles.map { Words.sentence($0.reason) }.joined(separator: " ") } else if let last = m.beats.last {
                "Last \(m.config.kind.calls ? "heard" : "checked") \(ago(last.at.timeIntervalSince1970)), \(m.config.kind == .heartbeat ? "expected" : m.config.kind == .server ? "tells" : "looks") every \(every)."
            } else { "Expected every \(every)." }
        }
        let quiet = Date(timeIntervalSince1970: Double(m.config.quietUntil))
        return quiet > Date() ? t + " No messages until \(quiet.formatted(date: .abbreviated, time: .shortened))." : t
    }
    private var tiles: some View {
        Columns {
            if m.config.kind == .server, let s = m.sample {
                let memory = Double(s.memory.used) / Double(max(1, s.memory.total)) * 100
                Tile(name: "Processor", value: Words.percent(s.cpu.used), detail: "Load " + s.load.map { String(format: "%.2f", $0) }.joined(separator: "  "), meter: Meter(share: s.cpu.used, label: "Processor", warn: 80, bad: 95))
                Tile(name: "Memory", value: Words.percent(memory), detail: "\(s.memory.used.bytes) of \(s.memory.total.bytes)", meter: Meter(share: memory, label: "Memory", warn: 85, bad: 95))
            } else if !m.config.kind.calls { Tile(name: "Answer time", value: m.lastAnswer.map(Words.milliseconds) ?? "–", detail: "at the last answer") }
            Tile(name: "Up, last 24 hours", value: Words.uptime(h?.uptime.day), detail: m.facts?.system ?? "")
            Tile(name: "Up, last 30 days", value: Words.uptime(h?.uptime.month))
            if let c = m.certificate {
                let left = (c.until - Date().timeIntervalSince1970) / 86400
                Tile(name: "Certificate", value: left > 0 ? Words.count(Int(left), "day") : "Ended", detail: "left, from \(c.issuer)", tone: left < 7 ? .bad : left < 14 ? .warn : .none)
            } else { Tile(name: "Up, last year", value: Words.uptime(h?.uptime.year)) }
        }
    }
    private var days: [Beat.Result?] {
        let c = Calendar.current, today = c.startOfDay(for: Date())
        let known = Dictionary((h?.days ?? []).map { (c.startOfDay(for: Date(timeIntervalSince1970: $0.at)), $0) }) { a, _ in a }
        return (0..<90).map { i in
            guard let d = c.date(byAdding: .day, value: i - 89, to: today).flatMap({ known[$0] }), d.up + d.down > 0 else { return nil }
            let up = Double(d.up) / Double(d.up + d.down) * 100
            return up >= 99.9 ? .up : up >= 95 ? .unsure : .down
        }
    }
    @ViewBuilder private func charts(_ h: MonitorHistory) -> some View {
        if m.config.kind == .server {
            let n = h.numbers, times = n.map { Date(timeIntervalSince1970: $0.at) }
            Columns(least: 380) {
                one("Processor", times, n.map(\.cpu)) { [("at most", Words.percent(n[$0].cpuTop))] }
                one("Memory", times, n.map(\.memory)) { [("at most", Words.percent(n[$0].memoryTop))] }
                one("Fullest Disk", times, n.map(\.disk)) { _ in [] }
                TimeChart(title: "Network", times: times, series: [.init(name: "In", color: Look.chart1, values: n.map(\.received)), .init(name: "Out", color: Look.chart2, values: n.map(\.sent))], format: rate, form: .line)
            }
        } else if m.config.kind != .heartbeat {
            TimeChart(title: "Answer Time", times: h.points.map { Date(timeIntervalSince1970: $0.at) }, series: [.init(name: "Average", color: Look.chart1, values: h.points.map(\.ms))], format: Words.milliseconds, height: 200) { i in
                let p = h.points[i]
                return [("at most", p.slowest.map(Words.milliseconds) ?? "–"), ("failed", "\(p.down) of \(p.up + p.down)")]
            }
        }
    }
    private func one(_ title: String, _ times: [Date], _ v: [Double], more: @escaping (Int) -> [(String, String)]) -> some View {
        TimeChart(title: title, times: times, series: [.init(name: "In use", color: Look.chart1, values: v)], format: Words.percent, max: 100, more: more)
    }
    private var containers: some View {
        Box("Containers") {
            switch m.containerReport?.kind {
            case nil: Text("Waiting for the server to send them, which takes up to two minutes. If nothing comes, its script is older than this setting: put it on the server again.").foregroundStyle(Look.textFaint)
            case "missing": Text("Neither Docker nor Podman is on this server.").foregroundStyle(Look.textFaint)
            case "closed": Text("The user the monitor runs as may not use Docker.").foregroundStyle(Look.textFaint)
            default:
                let list = m.containerReport?.list ?? []
                if list.isEmpty { Text("There are no containers on this server.").foregroundStyle(Look.textFaint) } else {
                    Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: Look.row) {
                        ForEach(list, id: \.name) { c in
                            GridRow {
                                HStack(spacing: 6) { ToneDot(tone: c.isWrong ? .warn : c.state == "running" ? .ok : .none); Text(c.name).font(.callout.monospaced()).lineLimit(1) }
                                Text(c.status.isEmpty ? c.state : c.status).foregroundStyle(Look.textSoft).frame(maxWidth: .infinity, alignment: .leading)
                            }
                        }
                    }
                    .font(.callout)
                }
            }
        }
    }
    private func incidents(_ h: MonitorHistory) -> some View {
        Box("What Happened") {
            if h.incidents.isEmpty { Text("Nothing went wrong so far.").foregroundStyle(Look.textFaint) } else {
                Grid(alignment: .topLeading, horizontalSpacing: 16, verticalSpacing: Look.row) {
                    ForEach(Array(h.incidents.enumerated()), id: \.offset) { _, i in
                        GridRow {
                            Text(Date(timeIntervalSince1970: i.began).formatted(date: .abbreviated, time: .shortened)).foregroundStyle(Look.textSoft).fixedSize()
                            (Text(names[i.kind] ?? (i.kind.hasPrefix("container") ? "Container" : Words.sentence(i.kind))).bold() + Text("  " + Words.sentence(i.reason))).frame(maxWidth: .infinity, alignment: .leading)
                            if let e = i.ended { Text(Words.duration(e - i.began)).fixedSize() } else { Chip("Still", tone: i.kind == "down" ? .bad : .warn) }
                        }
                    }
                }
                .font(.callout).monospacedDigit()
            }
        }
    }
    private let names = ["down": "Down", "certificate": "Certificate", "cpu": "Processor", "memory": "Memory", "disk": "Disk", "updates": "Updates"]
}

private struct CallHere: View {
    let m: Monitor
    @Environment(AppModel.self) private var app
    var body: some View {
        let only = app.monitors.publicAddress == nil ? app.monitors.server.map { app.library.host($0)?.value.title ?? "its own server" } : nil
        let line = "curl -fsS -m 10 --retry 3 -o /dev/null \(app.monitors.publicAddress ?? app.monitors.hub?.absoluteString ?? "")/api/beat/\(m.token ?? "")"
        Box("Call This Address When the Job Is Done") {
            HStack { Text(line).font(.callout.monospaced()).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading); Button("Copy") { Clipboard.text = line } }
            Text("For a backup, put it at the end: `backup.sh && curl …` Then no call comes when the backup fails. Anyone who knows the address can call it.").font(.callout).foregroundStyle(Look.textSoft)
            if let only { Text("This works for jobs on \(only) only: the hub is not open to other machines.").font(.callout).foregroundStyle(Look.warn) }
        }
    }
}

private struct WatchServerView: View {
    let host: String
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var address = ""
    @State private var busy = false
    @State private var security = true
    var body: some View {
        let h = app.library.host(host)?.value, reach = app.monitors.address(from: host)
        let here = address.range(of: "^https?://(localhost|127\\.|\\[::1\\])", options: .regularExpression) != nil
        Editor(title: "Watch \(h?.title ?? "")", save: busy ? "Setting Up…" : "Set Up over SSH", canSave: !busy && address.range(of: "^https?://.", options: .regularExpression) != nil, height: 500) {
            busy = true
            Task {
                do { let id = try await app.monitors.watch(host: host, address: address, security: security); app.monitors.open = id; dismiss() } catch { app.report(error) }
                busy = false
            }
            return false
        } content: {
            Section {
                Text("A small shell script is put on this server and runs every minute as the user who logs in. It sends how busy the processor, memory, disks and network are, and the server's name and system.")
                Text("It sends no logs, file names or passwords, and nobody can log in through it. Deleting the monitor removes the script again.").foregroundStyle(Look.textSoft)
            }
            Section {
                Toggle("Watch its security too", isOn: $security)
            } footer: { Hint("Runs as the administrator. Also sends who logged in and from where, the names of users, fingerprints of keys and open ports. You hear about a new login and about changes to users, keys, ports and the SSH server.") }
            if reach == nil || app.monitors.server == nil { Section {
                FormField("Your hub, as this server reaches it", text: $address).plainTyping()
                if here, let a = h?.address, a != "localhost", !a.hasPrefix("127.") { Label("This address means “this computer” to every machine, so the server would look for the hub on itself.", systemImage: "exclamationmark.triangle").foregroundStyle(Look.warn) }
            } footer: { Hint(reach == nil ? "Your hub is not open to other machines, so this server cannot tell it how busy it is. That needs an address with your domain for the hub. Whether this server is up you can watch without it: with a ping or port monitor." : "Use the address with your domain once the hub runs on a machine of its own.") } }
        }
        .overlay { if let q = app.prompts.question(for: nil) { QuestionCard(question: q).id(q.id) } }
        .onAppear { address = app.monitors.address(from: host) ?? "" }
    }
}
