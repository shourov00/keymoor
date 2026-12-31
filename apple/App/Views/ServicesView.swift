import AppLogic
import SwiftUI

struct ServicesPage: View {
    let server: ServerWatch
    var body: some View {
        Page {
            Loader(server: server, on: AnyHashable(0), wait: "Reading services and containers…", root: "Only an administrator can read this.") { try await server.inspector.inventory() } content: { data, again, busy in
                InventoryView(server: server, data: data, again: again, busy: busy)
            }
            .kept("services")
        }
    }
}

private struct InventoryView: View {
    private enum Only { case all, running, failed }
    private struct Act { let isContainer: Bool; let name: String; let action: PowerAction }
    let server: ServerWatch
    let data: Inventory
    let again: () -> Void
    let busy: Bool
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var search = ""
    @State private var only = Only.all
    @State private var asks: Act?
    @Environment(\.horizontalSizeClass) private var size
    @ScaledMetric(relativeTo: .caption) private var stateWidth = 92.0
    @ScaledMetric(relativeTo: .callout) private var startsWidth = 104.0
    var body: some View {
        let services = data.services.filter { fits($0.name + " " + $0.description) && (only == .all || $0.state == (only == .running ? "active" : "failed")) }
        let containers = data.containers.filter { fits("\($0.name) \($0.image) \($0.project)") && (only == .all || ($0.state == "running") == (only == .running)) }
        let ports = data.ports.filter { fits("\($0.port) \($0.program) \($0.address)") }
        let failed = data.services.filter { $0.state == "failed" }.count
        HStack {
            FilterField(prompt: "Filter by name or port", text: $search).frame(maxWidth: 340)
            Spacer(minLength: 0)
            Picker("Show", selection: $only) { Text("All").tag(Only.all); Text("Running").tag(Only.running); Text(failed > 0 ? "Failed (\(failed))" : "Failed").tag(Only.failed) }.pickerStyle(.segmented).labelsHidden().fixedSize()
            AgainButton(busy: busy, action: again)
        }
        .confirmationDialog(asks.map { "\($0.action == .stop ? "Stop" : "Restart") \(short($0.name))?" } ?? "", isPresented: Binding { asks != nil } set: { if !$0 { asks = nil } }, titleVisibility: .visible) {
            if let a = asks { Button(a.action == .stop ? "Stop" : "Restart", role: a.action == .stop ? .destructive : nil) { run(a) } }
        } message: { if let a = asks { Text(warning(a)) } }
        if data.hasContainers, data.containersClosed { AsRoot(server, "This user may not see the containers on this server.") }
        if !containers.isEmpty {
            Box("Containers") {
                table {
                    GridRow { Text("Name"); Text("State"); Text("Processor").gridColumnAlignment(.trailing); Text("Memory"); Text("Ports"); Text("") }.font(.caption).foregroundStyle(Look.textFaint)
                    ForEach(containers, id: \.id) { c in
                        GridRow {
                            two(c.name, (c.project.isEmpty ? "" : c.project + ", ") + c.image)
                            VStack(alignment: .leading, spacing: 2) { state(c.state); Text(c.status).font(.caption).foregroundStyle(Look.textFaint).lineLimit(1) }
                            Text(c.cpu.map(Words.percent) ?? ""); Text(c.memory).lineLimit(1)
                            Text(c.ports).font(.caption.monospaced()).foregroundStyle(Look.textSoft).lineLimit(1).frame(maxWidth: 180, alignment: .leading).help(c.ports)
                            menu(c.name, isContainer: true, on: c.state == "running", log: .container(name: c.name))
                        }
                    }
                }
            } extra: { Text("\(containers.count)") }
        }
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: 12) { servicesBox(services).frame(minWidth: 400); portsBox(ports).frame(minWidth: 400) }
            VStack(spacing: Look.gap) { servicesBox(services); portsBox(ports) }
        }
    }
    private func servicesBox(_ services: [Service]) -> some View {
        Box("Services") {
            if !data.hasServices { Text("This server does not use systemd, so its services cannot be listed.").foregroundStyle(Look.textFaint) } else if services.isEmpty { Text(only == .failed ? "No service has failed." : "Nothing matches.").foregroundStyle(Look.textFaint) } else {
                // Only the rows on the screen exist. With a menu for each of 170 services at once the Mac app stopped answering.
                LazyVStack(alignment: .leading, spacing: Look.row) {
                    HStack(spacing: 14) {
                        Text("Name").frame(maxWidth: .infinity, alignment: .leading)
                        Text("State").frame(width: stateWidth, alignment: .leading)
                        if size != .compact { Text("With the Server").frame(width: startsWidth, alignment: .leading) }
                        Color.clear.frame(width: menuWidth, height: 1)
                    }
                    .font(.caption).foregroundStyle(Look.textFaint)
                    ForEach(services, id: \.name) { s in
                        HStack(spacing: 14) {
                            two(short(s.name), s.description)
                            state(s.state == "active" && s.detail == "exited" ? "done" : s.state).help(s.detail).frame(width: stateWidth, alignment: .leading)
                            if size != .compact { Text(s.enabled.map { $0 ? "Starts" : "Does not start" } ?? "").foregroundStyle(Look.textSoft).lineLimit(1).frame(width: startsWidth, alignment: .leading) }
                            menu(s.name, isContainer: false, on: s.state == "active", log: .service(name: s.name)).frame(width: menuWidth)
                        }
                    }
                }
                .font(.callout).monospacedDigit()
            }
        } extra: { if data.hasServices { Text("\(services.count)") } }
    }
    private func portsBox(_ ports: [OpenPort]) -> some View {
        Box("Open Ports") {
            table {
                GridRow { Text("Port"); Text("Program"); Text("Reachable") }.font(.caption).foregroundStyle(Look.textFaint)
                ForEach(Array(ports.enumerated()), id: \.offset) { _, p in
                    GridRow {
                        Text("\(String(p.port))/\(p.protocol)").font(.callout.monospaced())
                        Text(p.program.isEmpty ? "not shown to this user" : p.program).foregroundStyle(p.program.isEmpty ? Look.textFaint : Look.text).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                        Chip(p.public ? "Everywhere" : "This server only", tone: p.public ? .info : .none).help(p.address)
                    }
                }
            }
            Text("A firewall in front of the server can still block a port that is listed as reachable.").font(.caption).foregroundStyle(Look.textFaint)
        } extra: { Text("\(ports.filter(\.public).count) reachable from outside") }
    }
    private var menuWidth: Double {
        #if os(iOS)
        44
        #else
        24
        #endif
    }
    private func fits(_ t: String) -> Bool { search.isEmpty || t.localizedCaseInsensitiveContains(search) }
    private func short(_ n: String) -> String { n.hasSuffix(".service") ? String(n.dropLast(8)) : n }
    private func table<C: View>(@ViewBuilder _ rows: () -> C) -> some View { Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: Look.row, content: rows).font(.callout).monospacedDigit() }
    private func two(_ a: String, _ b: String) -> some View {
        VStack(alignment: .leading, spacing: 1) { Text(a).lineLimit(1); if !b.isEmpty { Text(b).font(.caption).foregroundStyle(Look.textFaint).lineLimit(1) } }.frame(maxWidth: .infinity, alignment: .leading).help(b)
    }
    private func state(_ s: String) -> some View {
        let (name, tone): (String, Tone) = switch s {
        case "active", "running": ("Running", .ok)
        case "done": ("Done", .ok)
        case "inactive", "exited": ("Stopped", .none)
        case "failed", "dead": ("Failed", .bad)
        case "activating": ("Starting", .warn)
        case "deactivating": ("Stopping", .none)
        case "restarting": ("Restarting", .warn)
        case "reloading": ("Reloading", .warn)
        case "created": ("Not started", .none)
        default: (Words.sentence(s), .none)
        }
        return Chip(name, tone: tone)
    }
    private func menu(_ name: String, isContainer: Bool, on: Bool, log: LogSource) -> some View {
        Menu {
            Button("Show Its Log", systemImage: "text.book.closed") { (window.dashboardLog, window.dashboardPage) = (log, isContainer ? .containers : .logs) }
            Divider()
            if on {
                Button("Restart…", systemImage: "arrow.clockwise") { asks = .init(isContainer: isContainer, name: name, action: .restart) }
                Button("Stop…", systemImage: "stop", role: .destructive) { asks = .init(isContainer: isContainer, name: name, action: .stop) }
            } else { Button("Start", systemImage: "play") { run(.init(isContainer: isContainer, name: name, action: .start)) } }
        } label: { Dots() }
        .iconMenu().accessibilityLabel("More for \(name)")
    }
    private func warning(_ a: Act) -> String {
        if a.action == .restart { return "It is away for a moment." }
        let lets = !a.isContainer && (a.name.hasPrefix("ssh.") || a.name.hasPrefix("sshd.") || a.name.hasPrefix("ssh@") || a.name.hasPrefix("sshd@"))
        return lets ? "This is what lets you in. Once it stops you may not get back into this server." : "Whoever uses it now is cut off."
    }
    private func run(_ a: Act) {
        app.attempt {
            defer { again() }
            if a.isContainer { try await server.inspector.changeContainer(id: a.name, action: a.action) } else { try await server.inspector.changeService(name: a.name, action: a.action) }
            app.report("\(short(a.name)) was \(a.action == .start ? "started" : a.action == .stop ? "stopped" : "restarted")")
        }
    }
}
