import AppLogic
import SwiftUI

extension Tone {
    init(_ l: Level) {
        self = switch l {
        case .danger: .bad
        case .warning: .warn
        case .notice: .none
        case .fine: .ok
        }
    }
    init(level: String) { self = level == "danger" ? .bad : level == "warning" ? .warn : level == "fine" ? .ok : .none }
}
extension Fix {
    var button: String {
        switch self {
        case .keysOnly: "Allow Keys Only"
        case .guard: "Install fail2ban"
        case .autoUpdates: "Install Them by Themselves"
        }
    }
    var question: String {
        switch self {
        case .keysOnly: "Stop accepting passwords over SSH?"
        case .guard: "Install fail2ban on this server?"
        case .autoUpdates: "Let security updates install themselves?"
        }
    }
    var explanation: String {
        switch self {
        case .keysOnly: "Nobody can log in to this server with a password any more, only with a key. The app then tries to get in with a key itself and takes the change back if it cannot. Whoever is logged in stays logged in."
        case .guard: "It comes from the system's own packages. After a few wrong passwords from one address, that address is locked out for an hour."
        case .autoUpdates: "The system's own updater installs security updates every day. Other updates and restarts stay with you."
        }
    }
    var done: String {
        switch self {
        case .keysOnly: "Only keys can log in now."
        case .guard: "fail2ban is watching the SSH server."
        case .autoUpdates: "Security updates install themselves now."
        }
    }
}

struct Found: Identifiable {
    let id: String
    let tone: Tone
    let title: String
    let text: String
    var fix: Fix?
}
struct FindingsList: View {
    let list: [Found]
    var fix: (Fix) -> Void = { _ in }
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(list.enumerated()), id: \.element.id) { i, f in
                if i > 0 { Divider() }
                // On a phone the button would leave a few words per line.
                let line = size == .compact ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8)) : AnyLayout(HStackLayout(alignment: .center, spacing: 12))
                line {
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Circle().fill(f.tone == .none ? Look.textFaint : f.tone.ink).frame(width: 8, height: 8).alignmentGuide(.firstTextBaseline) { $0[.bottom] - 1 }.accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(f.title).fontWeight(.medium)
                            if !f.text.isEmpty { Text(f.text).font(.callout).foregroundStyle(Look.textSoft).fixedSize(horizontal: false, vertical: true) }
                        }
                        .frame(maxWidth: 620, alignment: .leading)
                        Spacer(minLength: 0)
                    }
                    if let x = f.fix { Button(x.button) { fix(x) }.fixedSize().padding(.leading, size == .compact ? 18 : 0) }
                }
                .padding(.vertical, Look.row)
            }
        }
    }
}

struct SecurityPage: View {
    let server: ServerWatch
    var body: some View {
        Page {
            Loader(server: server, on: AnyHashable(0), wait: "Looking at how this server is locked…", root: "Only an administrator can read this.") { try await server.inspector.security() } content: { look, again, busy in
                SecurityView(server: server, look: look, again: again, busy: busy)
            }
            .kept("security").first { try await server.inspector.securityQuick() }
        }
    }
}

private struct SecurityView: View {
    let server: ServerWatch
    let look: SecurityLook
    let again: () -> Void
    let busy: Bool
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var asks: Fix?
    @State private var blocks: String?
    @State private var address = ""
    @State private var working = false
    @State private var tries: LoginReport?
    var body: some View {
        let f = look.facts
        let open = look.findings.filter { $0.level != .fine }, fine = look.findings.filter { $0.level == .fine }
        let tone: Tone = open.contains { $0.level == .danger } ? .bad : open.contains { $0.level == .warning } ? .warn : open.isEmpty ? .ok : .none
        Sign(tone: tone, title: open.isEmpty ? "Nothing to Change" : "\(open.count) \(open.count == 1 ? "Thing" : "Things") to Look At", text: summary(fine.count), symbol: tone == .none ? "info" : nil)
            .confirmationDialog(asks?.question ?? "", isPresented: Binding { asks != nil } set: { if !$0 { asks = nil } }, titleVisibility: .visible) {
                if let x = asks { Button(x.button) { change(x.done) { try await server.inspector.fixSecurity(fix: x) } } }
            } message: { Text(asks?.explanation ?? "") }
            .confirmationDialog("Block \(blocks ?? "")?", isPresented: Binding { blocks != nil } set: { if !$0 { blocks = nil } }, titleVisibility: .visible) {
                if let a = blocks { Button("Block", role: .destructive) { address = ""; change("\(a) is blocked.") { try await server.inspector.blockAddress(address: a) } } }
            } message: { Text("Nothing from this address reaches the server any more, on any port. You can take it back here.") }
        if !f.complete { AsRoot(server, "An ordinary user cannot see passwords, other people's keys or the firewall.") }
        if !open.isEmpty {
            Box("What to Change") { FindingsList(list: open.map(found)) { asks = $0 } } extra: { if working { ProgressView().controlSize(.small) } }
        }
        watching
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: 12) { people(f).frame(minWidth: 420); keptOut(f).frame(minWidth: 320) }
            VStack(spacing: Look.gap) { people(f); keptOut(f) }
        }
        WazuhBox(server: server, agent: look.wazuh, change: change)
        if !fine.isEmpty { Box("What Is Fine") { FindingsList(list: fine.map(found)) } }
        AgainButton(busy: busy || working, action: again)
            .task(id: server.isRoot) {
                tries = server.remembered["tries"] as? LoginReport
                guard let t = try? await server.inspector.loginReport(minutes: 1440) else { return }
                tries = t
                server.remembered["tries"] = t
            }
    }
    private func found(_ f: Finding) -> Found { .init(id: f.id, tone: Tone(f.level), title: f.title, text: f.text, fix: f.fix) }
    private func summary(_ fine: Int) -> String {
        let checks = "\(Words.count(fine, "check")) fine."
        guard let t = tries else { return checks }
        return checks + (t.failed == 0 ? " No wrong logins in the last 24 hours." : " \(Words.count(Int(t.failed), "wrong login")) in the last 24 hours from \(Words.count(Int(t.addressCount), "address", "addresses")).")
    }
    /// Changes need the administrator; asks for that first.
    private func change(_ done: String, _ work: @escaping () async throws -> Void) {
        working = true
        Task {
            defer { working = false; again() }
            do {
                if !server.isRoot { try await server.setRoot(true) }
                try await work()
                app.report(done)
            } catch { app.report(error) }
        }
    }
    @ViewBuilder private var watching: some View {
        if app.monitors.hub != nil {
            if let m = app.hubs.find(host: server.id)?.monitor, m.config.security == true {
                Note("Your monitor tells you when somebody new logs in or when users, keys or open ports change.", symbol: HomeSection.monitor.symbol) { Button("What Happened") { window.monitorServer(server.id) } }
            } else {
                Note("This is how it looks now. A monitor tells you around the clock when somebody new logs in or something here changes.", symbol: HomeSection.monitor.symbol) { Button("Watch Around the Clock") { window.monitorServer(server.id) } }
            }
        }
    }
    private func people(_ f: SecurityFacts) -> some View {
        Box("Who Can Get In") {
            Grid(alignment: .topLeading, horizontalSpacing: 14, verticalSpacing: Look.row) {
                GridRow { Text("User"); Text("Rights"); Text("Keys That May Log In") }.font(.caption).foregroundStyle(Look.textFaint)
                ForEach(f.accounts, id: \.name) { a in
                    let keys = f.keys.filter { $0.user == a.name }
                    GridRow {
                        VStack(alignment: .leading, spacing: 1) { Text(a.name).lineLimit(1); Text(a.shell).font(.caption.monospaced()).foregroundStyle(Look.textFaint).lineLimit(1) }
                        VStack(alignment: .leading, spacing: 4) {
                            if a.uid == 0 { Chip("Administrator", tone: .info) } else if a.admin { Chip("May Use sudo", tone: .info) } else { Chip("Ordinary") }
                            if a.noPassword { Chip("No Password", tone: .bad) }
                        }
                        VStack(alignment: .leading, spacing: 3) {
                            if keys.isEmpty { Text(f.complete ? "None" : "Not shown to this user").foregroundStyle(Look.textFaint) }
                            ForEach(keys, id: \.fingerprint) { k in
                                (Text(k.comment.isEmpty ? k.fingerprint : k.comment) + Text("  " + k.kind).foregroundStyle(Look.textFaint)).lineLimit(1).truncationMode(.middle).help(k.fingerprint)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
            .font(.callout)
        } extra: { Text(Words.count(f.keys.count, "key")) }
    }
    private func keptOut(_ f: SecurityFacts) -> some View {
        let blocked = Set(f.blocked.map(\.address))
        let guessers = (tries?.addresses ?? []).filter { !blocked.contains($0.name) && $0.name != f.from }.prefix(5)
        return Box("Kept Out") {
            if !f.blocked.isEmpty {
                Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: Look.row) {
                    ForEach(Array(f.blocked.enumerated()), id: \.offset) { _, b in
                        GridRow {
                            Text(b.address).font(.callout.monospaced()).textSelection(.enabled)
                            Text(b.by == "fail2ban" ? "by fail2ban, for a while" : b.by == "iptables" ? "until the server restarts" : "by \(b.by)").font(.callout).foregroundStyle(Look.textSoft).frame(maxWidth: .infinity, alignment: .leading)
                            Button("Let In") { change("\(b.address) may come back.") { try await server.inspector.unblockAddress(address: b.address) } }
                        }
                    }
                }
            }
            if !guessers.isEmpty {
                Text("Guessed passwords most often today").font(.caption).foregroundStyle(Look.textFaint)
                Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: Look.row) {
                    ForEach(Array(guessers), id: \.name) { g in
                        GridRow {
                            Text(g.name).font(.callout.monospaced()).textSelection(.enabled)
                            Text(Words.count(Int(g.count), "try", "tries")).font(.callout).monospacedDigit().foregroundStyle(Look.textSoft).frame(maxWidth: .infinity, alignment: .leading)
                            Button("Block") { blocks = g.name }
                        }
                    }
                }
            }
            HStack {
                TextField("Address to block", text: $address, prompt: Text("203.0.113.7")).textFieldStyle(.roundedBorder).plainTyping().font(.callout.monospaced()).onSubmit(block)
                Button("Block", action: block).disabled(address.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            if let last = tries?.logins.first { Text("Last login: \(last.user) from \(last.address), \(ago(last.at)).").font(.caption).foregroundStyle(Look.textFaint) }
        } extra: { if !f.blocked.isEmpty { Text("\(f.blocked.count)") } }
    }
    private func block() {
        let a = address.trimmingCharacters(in: .whitespaces)
        if !a.isEmpty { blocks = a }
    }
}

/// The Wazuh agent on this server. What it finds is shown by Wazuh itself.
private struct WazuhBox: View {
    let server: ServerWatch
    let agent: WazuhAgent
    let change: (String, @escaping () async throws -> Void) -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL
    @State private var connects = false
    @State private var removes = false
    var body: some View {
        Box("Wazuh") {
            if !agent.installed {
                words("Wazuh is a free security platform that reads logs, watches files for changes and looks for known weaknesses on many servers at once. It needs a Wazuh server of your own, on another machine or in Docker. This server then gets its agent.")
                Button("Connect to Wazuh…") { connects = true }
            } else if agent.server {
                words("This machine is a Wazuh server itself. Other servers send it what their agents see.")
            } else if !agent.known {
                words("The Wazuh agent is on this server. Only an administrator can see how it is doing.")
            } else {
                Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: Look.row) {
                    GridRow { Text("Reports to").foregroundStyle(Look.textFaint); Text(agent.manager).font(.callout.monospaced()).textSelection(.enabled) }
                    GridRow { Text("Last answer").foregroundStyle(Look.textFaint); Text(agent.heard.isEmpty ? "None so far" : agent.heard) }
                    GridRow { Text("Version").foregroundStyle(Look.textFaint); Text(agent.version) }
                }
                .font(.callout).monospacedDigit()
                if agent.running, agent.status != "connected" { words("The agent runs, but your Wazuh server has not answered. Check that \(agent.manager) is right, that ports 1514 and 1515 are open there, and whether it asks for a password.") }
                HStack {
                    Button("Point Elsewhere…") { connects = true }
                    Button("Remove…") { removes = true }
                    if let u = URL(string: app.preferences.wazuhDashboard), u.scheme?.hasPrefix("http") == true { Button("Open Wazuh", systemImage: "arrow.up.right.square") { openURL(u) } }
                }
            }
        } extra: { Chip(state.0, tone: state.1) }
        .sheet(isPresented: $connects) { WazuhConnect(server: server, agent: agent, change: change) }
        .confirmationDialog("Remove the Wazuh agent from this server?", isPresented: $removes, titleVisibility: .visible) {
            Button("Remove", role: .destructive) { change("The Wazuh agent is gone.") { try await server.inspector.wazuhRemove() } }
        } message: { Text("Your Wazuh server stops hearing from this server. What it already knows stays there.") }
    }
    private func words(_ t: String) -> some View { Text(t).font(.callout).foregroundStyle(Look.textSoft).fixedSize(horizontal: false, vertical: true) }
    private var state: (String, Tone) {
        if !agent.installed { return ("Not Connected", .none) }
        if agent.server { return ("Wazuh Server", .info) }
        if !agent.known { return ("Installed", .none) }
        if !agent.running { return ("Stopped", .bad) }
        return agent.status == "connected" ? ("Connected", .ok) : agent.status == "pending" ? ("Waiting for the Wazuh Server", .warn) : ("Cannot Reach the Wazuh Server", .bad)
    }
}

private struct WazuhConnect: View {
    let server: ServerWatch
    let agent: WazuhAgent
    let change: (String, @escaping () async throws -> Void) -> Void
    @Environment(AppModel.self) private var app
    @State private var manager = ""
    @State private var password = ""
    @State private var name = ""
    @State private var version = ""
    @State private var dashboard = ""
    var body: some View {
        let m = manager.trimmingCharacters(in: .whitespaces)
        let fits = m.range(of: "^[A-Za-z0-9][A-Za-z0-9.:_-]*$", options: .regularExpression) != nil
        Editor(title: agent.installed ? "Point the Wazuh Agent Elsewhere" : "Connect This Server to Wazuh", save: agent.installed ? "Change" : "Install the Agent", canSave: fits, height: 520) {
            (app.preferences.wazuhServer, app.preferences.wazuhDashboard) = (m, dashboard.trimmingCharacters(in: .whitespaces))
            change(agent.installed ? "The agent now reports to \(m)." : "The Wazuh agent is on and looks for your Wazuh server.") { [name, password, version] in
                try await server.inspector.wazuhInstall(manager: m, name: name, password: password, version: version)
            }
            return true
        } content: {
            if !agent.installed { Section { Text("The Wazuh agent comes from packages.wazuh.com and runs as the administrator. It reads this server's logs, watches files for changes and looks for known weaknesses, and sends that to your Wazuh server, which judges it.") } }
            Section {
                FormField("Your Wazuh server", text: $manager, prompt: Text("wazuh.example.com")).plainTyping()
            } footer: { Hint(!m.isEmpty && !fits ? "A name or an address, without https:// and without a port." : "Its name or address as this server reaches it. Ports 1514 and 1515 must be open there.") }
            Section { SecretField(title: "Password for new agents", text: $password) } footer: { Hint("Only if your Wazuh server asks for one. This app does not keep it.") }
            MoreOptions {
                if !agent.installed {
                    Section {
                        FormField("Name on the Wazuh server", text: $name)
                        FormField("Agent version", text: $version, prompt: Text("newest")).plainTyping()
                    } footer: { Hint("An agent must not be newer than your Wazuh server. Give the server's version if it is an older one, such as 4.9.2.") }
                }
                Section { FormField("Address of your Wazuh dashboard", text: $dashboard, prompt: Text("https://wazuh.example.com")).plainTyping() } footer: { Hint("Only to open it from here.") }
            }
        }
        .onAppear {
            manager = agent.manager.isEmpty || agent.manager == "MANAGER_IP" ? app.preferences.wazuhServer : agent.manager
            (name, dashboard) = (app.library.host(server.id)?.value.title ?? "", app.preferences.wazuhDashboard)
        }
    }
}

struct WatchedSecurity: View {
    let m: Monitor
    let host: String?
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var seen: SecurityWatch?
    var body: some View {
        if m.config.security != true {
            if let host { Note("Logins and changes to users, keys and open ports are not watched on this server.", symbol: "checkmark.shield") { Button("Watch Them Too") { app.monitors.settingUp = host } } }
        } else {
            Group {
                HStack { Text("Security").font(.headline); Spacer(); if let host { Button("Lock It Better") { window.showDashboard(host, page: .security) } } }
                if let seen, seen.at != nil {
                    let open = (seen.findings ?? []).filter { $0.level != "fine" }
                    Box(open.isEmpty ? "Nothing to Change" : "To Look At") {
                        if !open.isEmpty { FindingsList(list: open.map { .init(id: $0.id, tone: Tone(level: $0.level), title: $0.title, text: $0.text) }) }
                    } extra: { Text(seen.failedWeek == 0 ? "No wrong logins in 7 days" : "\(Words.count(seen.failedDay, "wrong login")) in 24 hours, \(seen.failedWeek.formatted()) in 7 days") }
                    Box("What Changed") {
                        Grid(alignment: .topLeading, horizontalSpacing: 16, verticalSpacing: Look.row) {
                            ForEach(Array(seen.events.enumerated()), id: \.offset) { _, e in
                                GridRow {
                                    Text(Date(timeIntervalSince1970: e.at).formatted(date: .abbreviated, time: .shortened)).foregroundStyle(Look.textSoft).fixedSize()
                                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                                        let tone = Tone(level: e.level)
                                        Circle().fill(tone == .none ? Look.textFaint : tone.ink).frame(width: 8, height: 8).alignmentGuide(.firstTextBaseline) { $0[.bottom] - 1 }.accessibilityHidden(true)
                                        (Text(e.title).bold() + Text(e.text.isEmpty ? "" : "  " + e.text)).frame(maxWidth: .infinity, alignment: .leading)
                                    }
                                }
                            }
                        }
                        .font(.callout).monospacedDigit()
                    }
                } else { Text("Waiting for the first word from the server.").font(.callout).foregroundStyle(Look.textFaint) }
            }
            .task(id: m.beats.last?.at) { if let v = try? await app.monitors.security(m.id) { seen = v } }
        }
    }
}
