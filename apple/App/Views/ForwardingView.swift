import AppLogic
import SwiftUI

struct ForwardingView: View {
    @Environment(AppModel.self) private var app
    @State private var search = ""
    @State private var edited: PortRuleEntry?
    @State private var makes = false
    @State private var deleting: PortRuleEntry?
    var body: some View {
        let rules = app.library.rules.filter { search.isEmpty || ($0.value.label + $0.value.targetHost).localizedCaseInsensitiveContains(search) }
        VStack(spacing: 0) {
            if app.library.rules.isEmpty {
                Nothing(title: "No Rules", symbol: "arrow.left.arrow.right", text: "Reach a database behind a server, show a local web site to the world, or browse through a server.", button: "New Rule…") { makes = true }
            } else {
                // The counters move while something flows.
                TimelineView(.periodic(from: .now, by: 2)) { _ in
                    Page {
                        let on = rules.filter { app.tunnels.running[$0.id] != nil }.count
                        Heading("Rules", rules.count) { if on > 0 { Chip("\(on) running", tone: .ok) } }
                        Cards(least: 420) {
                            ForEach(rules) { r in
                                RuleRow(rule: r).padding(12).frame(maxWidth: .infinity, alignment: .leading).pressCard().onTapGesture { edited = r }.contextMenu { items(r) }
                            }
                        }
                    }
                }
            }
            #if os(iOS)
            Text("The system pauses tunnels when the app is in the background. They continue when you come back.").font(.caption).foregroundStyle(.secondary).padding(8)
            #endif
        }
        .navigationTitle(HomeSection.forwarding.title)
        .toolbar { BarItem { BarButton(title: "New Rule", symbol: "plus", isMain: true) { makes = true } } }
        .searches($search)
        .sheet(item: $edited) { RuleEditor(entry: $0) }
        .sheet(isPresented: $makes) { RuleWizard() }
        .confirmationDialog("Delete “\(deleting?.value.label ?? "")”?", isPresented: Binding { deleting != nil } set: { if !$0 { deleting = nil } }, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { if let r = deleting { app.tunnels.stop(r.id); app.change([.portRule]) { try app.core.delete(vaultId: r.vaultId, id: r.id, withContents: false) } } }
        }
    }
    @ViewBuilder private func items(_ r: PortRuleEntry) -> some View {
        let on = app.tunnels.running[r.id] != nil
        Button(on ? "Stop" : "Start", systemImage: on ? "stop" : "play") { app.tunnels.toggle(r.id) }
        Button("Edit…", systemImage: "pencil") { edited = r }
        Button("Duplicate", systemImage: "plus.square.on.square") { var v = r.value; v.label += " copy"; app.change([.portRule]) { _ = try app.core.savePortRule(vaultId: r.vaultId, id: nil, value: v) } }
        Divider()
        Button("Delete…", systemImage: "trash", role: .destructive) { deleting = r }
    }
}

extension PortRule {
    var summary: String {
        let here = "\(bindAddress.isEmpty ? "localhost" : bindAddress):\(bindPort)"
        return switch kind {
        case .local: "\(here) → \(targetHost):\(targetPort)"
        case .remote: "server \(here) → \(targetHost):\(targetPort)"
        case .dynamic: "SOCKS proxy at \(here)"
        }
    }
}
struct RuleRow: View {
    let rule: PortRuleEntry
    @Environment(AppModel.self) private var app
    var body: some View {
        let r = app.tunnels.running[rule.id]
        HStack(spacing: 12) {
            KindMark(symbol: rule.value.kind == .local ? "arrow.right.to.line" : rule.value.kind == .remote ? "arrow.left.to.line" : "globe", tone: r == nil ? .none : .ok, size: Look.icon)
            VStack(alignment: .leading, spacing: 2) {
                Text(rule.value.label.isEmpty ? rule.value.summary : rule.value.label).fontWeight(.semibold).lineLimit(1)
                Text(rule.value.summary + " · via " + (app.library.host(rule.value.hostId)?.value.title ?? "deleted host")).font(.caption).foregroundStyle(.secondary)
                if let r { Text(status(r)).font(.caption).foregroundStyle(color(r.state)) }
            }
            Spacer()
            if case .active(let port)? = r?.state, rule.value.kind == .local, let u = URL(string: "http://localhost:\(port)") { Link(destination: u) { Image(systemName: "safari") }.help("Open in the browser").accessibilityLabel("Open in the browser") }
            Toggle("Running", isOn: Binding { r != nil } set: { _ in app.tunnels.toggle(rule.id) }).labelsHidden().toggleStyle(.switch)
        }
        .padding(.vertical, 3)
    }
    private func color(_ s: ForwardState) -> Color { if case .active = s { Look.ok } else { Look.warn } }
    private func status(_ r: Tunnels.Running) -> String {
        switch r.state {
        case .connecting: return "Connecting…"
        case .waiting(let reason, let s): return "\(reason). Next try in \(s) s."
        case .stopped(let reason): return reason ?? "Stopped"
        case .active(let port):
            let s = r.stats
            return "Port \(port) · \(s.open) open, \(s.total) so far · ↑ \(s.sent.bytes) ↓ \(s.received.bytes)"
        }
    }
}

private struct RuleFields: View {
    @Binding var rule: PortRule
    let vault: String
    @Environment(AppModel.self) private var app
    var body: some View {
        Section {
            FormField("Name", text: $rule.label, prompt: Text("Optional"))
            Picker("Through", selection: $rule.hostId) {
                Text("Choose a host").tag("")
                ForEach(app.library.hosts.filter { $0.vaultId == vault && [nil, .ssh, .mosh].contains($0.value.settings.protocol) }) { Text($0.value.title).tag($0.id) }
            }
        }
        Section(rule.kind == .remote ? "The server listens at" : "This device listens at") {
            FormField("Port", value: $rule.bindPort, format: .number.grouping(.never)).numberKeys()
        }
        if rule.kind != .dynamic {
            Section(rule.kind == .remote ? "and leads to, as seen from here" : "and leads to, as seen from the server") {
                FormField("Address", text: $rule.targetHost, prompt: Text("localhost")).plainTyping()
                FormField("Port", value: $rule.targetPort, format: .number.grouping(.never)).numberKeys()
            }
        }
        let isOpen = !["", "localhost", "127.0.0.1", "::1"].contains(rule.bindAddress)
        MoreOptions(isUsed: isOpen || rule.autoStart) {
            Section {
                Toggle("Start with the app", isOn: $rule.autoStart)
                FormField("Listen at address", text: $rule.bindAddress, prompt: Text("localhost")).plainTyping()
                if isOpen { Label("Others in the network can use this port too.", systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(Look.warn) }
            }
        }
    }
}
extension PortRule {
    var isComplete: Bool { !hostId.isEmpty && bindPort > 0 && (kind == .dynamic || targetPort > 0) }
    mutating func complete() {
        if bindAddress.isEmpty { bindAddress = "127.0.0.1" }
        if kind != .dynamic, targetHost.isEmpty { targetHost = "localhost" }
    }
}
private struct RuleEditor: View {
    @State var entry: PortRuleEntry
    @Environment(AppModel.self) private var app
    var body: some View {
        Editor(title: "Port Forwarding", canSave: entry.value.isComplete, action: {
            entry.value.complete()
            return app.attempt { _ = try app.core.savePortRule(vaultId: entry.vaultId, id: entry.id, value: entry.value) } != nil
        }) {
            Picker("Kind", selection: $entry.value.kind) { Text("Local").tag(RuleKind.local); Text("Remote").tag(RuleKind.remote); Text("Dynamic").tag(RuleKind.dynamic) }
            RuleFields(rule: $entry.value, vault: entry.vaultId)
        }
    }
}
private struct RuleWizard: View {
    @Environment(AppModel.self) private var app
    @State private var rule = blankPortRule()
    @State private var vault = personal
    @State private var starts = true
    private let kinds: [(RuleKind, String, String, String)] = [
        (.local, "Local", "arrow.right.to.line", "Opens a port on this device that leads to something the server can reach, such as its database."),
        (.remote, "Remote", "arrow.left.to.line", "Opens a port on the server that leads back to this device or its network."),
        (.dynamic, "Dynamic", "globe", "A SOCKS proxy on this device. Programs that use it go out through the server."),
    ]
    var body: some View {
        Editor(title: "New Port Forwarding", save: "Create", canSave: rule.isComplete, height: 640, action: save) {
            Section {
                ForEach(kinds, id: \.1) { k, name, symbol, text in
                    Button { rule.kind = k } label: {
                        HStack { Image(systemName: symbol).font(.title3).frame(width: 30); VStack(alignment: .leading) { Text(name).bold(); Text(text).font(.callout).foregroundStyle(.secondary) }; Spacer(); if rule.kind == k { Image(systemName: "checkmark").foregroundStyle(.tint) } }.contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                }
            }
            VaultPicker(vault: $vault)
            Toggle("Start now", isOn: $starts)
            RuleFields(rule: $rule, vault: vault)
        }
    }
    private func save() -> Bool {
        rule.complete()
        guard let id = app.attempt({ try app.core.savePortRule(vaultId: vault, id: nil, value: rule) }) else { return false }
        app.library.refresh([.portRule])
        if starts { app.tunnels.start(id) }
        return true
    }
}

#if os(macOS)
struct TunnelMenu: View {
    @Environment(AppModel.self) private var app
    var body: some View {
        ForEach(app.library.rules) { r in Button((app.tunnels.running[r.id] == nil ? "Start " : "✓ Stop ") + (r.value.label.isEmpty ? r.value.summary : r.value.label)) { app.tunnels.toggle(r.id) } }
        Divider()
        Button("Quit \(Product.name)") { NSApp.terminate(nil) }
    }
}
#endif
