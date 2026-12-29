import AppLogic
import SwiftUI

struct HubConnection: View {
    @Environment(AppModel.self) private var app
    @State private var link = ""
    @State private var picks = false
    var body: some View {
        Page {
            if let p = app.monitors.problem { Note(p.localizedDescription, tone: .bad) }
            VStack(alignment: .leading, spacing: 14) {
                KindMark(symbol: HomeSection.monitor.symbol, tone: .info, size: 48)
                Text("Know When Something Goes Down").font(.title3.weight(.semibold))
                Text("A small program of yours, the hub, checks your websites, ports and servers around the clock and sends messages, also while this app is closed. It runs on one of your servers, and the app puts it there for you.").foregroundStyle(Look.textSoft)
                Button("Install on a Server…") { picks = true }.buttonStyle(.primary).controlSize(.large).accessibilityIdentifier("install-hub")
            }
            .fixedSize(horizontal: false, vertical: true).padding(24).frame(maxWidth: 640, alignment: .leading).raised()
            DisclosureGroup("I Already Have a Hub") {
                VStack(alignment: .leading, spacing: 14) {
                    Text("If the app put it on a server, choose that server above. Otherwise paste the address with a key at the end that the hub prints when it starts.").foregroundStyle(Look.textSoft)
                    HStack {
                        // As a plain string the prompt would turn into a blue link.
                        SecureField("Address of the hub", text: $link, prompt: Text(verbatim: "https://hub.example.com/#key=…")).textFieldStyle(.plain).plainTyping().accessibilityIdentifier("hub-link")
                            .fieldBox()
                        WorkButton("Connect") { try await app.monitors.connect(link); link = "" }.buttonStyle(.primary).disabled(link.isEmpty)
                    }
                }
                .fixedSize(horizontal: false, vertical: true).padding(.top, 10)
            }
            .padding(16).frame(maxWidth: 640, alignment: .leading).raised()
        }
        // One sheet after the other.
        .sheet(isPresented: $picks) { ServerPicker { h in Task { try? await Task.sleep(for: .milliseconds(500)); app.hubs.add(h) } } }
    }
}

struct HubInstall: View {
    let host: String
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var found: HubOnServer?
    @State private var problem = ""
    @State private var step: Monitors.InstallStep?
    @State private var work: Task<Void, Never>?
    var body: some View {
        let name = app.library.host(host)?.value.title ?? "the server", mine = app.monitors.server == host
        let action = found?.build == nil ? "Install" : mine ? "Update" : "Connect"
        SheetFrame(
            title: found?.build == nil ? "Install the Monitor" : mine ? "Update the Monitor" : "Already Installed",
            // Halfway through the change it is better to wait for the end.
            close: .init(title: "Cancel", isEnabled: step != .starting) { work?.cancel(); dismiss() },
            confirm: .init(title: action, isEnabled: found != nil && found?.problem == nil && step == nil) { run(joins: found?.build != nil && !mine) }
        ) {
            GroupedForm {
                if let step { Section { progress(step) } }
                if !problem.isEmpty { Section { Label(problem, systemImage: "exclamationmark.circle").foregroundStyle(Look.bad).textSelection(.enabled) } }
                if let found {
                    if found.problem == nil {
                        if found.build == nil { explanation(name) } else {
                            Section { Text(mine ? "The monitor on \(name) stops for a few seconds. What it watches, its history and who is told all stay. If the new version does not start, the old one comes back." : "The monitor runs on \(name) already. This device gets to see and change what it watches. Nothing on the server changes.") }
                        }
                    }
                } else if problem.isEmpty { Section { HStack(spacing: 10) { ProgressView().controlSize(.small); Text("Looking at \(name)…").foregroundStyle(Look.textSoft) } } } else { Section { Button("Try Again", action: look) } }
            }
        }
        #if os(macOS)
        .frame(width: 520, height: 520)
        #endif
        .interactiveDismissDisabled(step != nil)
        .overlay { if let q = app.prompts.question(for: nil) { QuestionCard(question: q).id(q.id) } }
        .onAppear(perform: look)
    }
    @ViewBuilder private func explanation(_ name: String) -> some View {
        Section {
            row("server.rack", "Where", app.library.host(host).map { $0.value.title == $0.value.address ? $0.value.title : "\($0.value.title), \($0.value.address)" } ?? name)
            row("shippingbox", "What", "One small program, about 14 MB, that starts by itself after a reboot.")
            row("lock", "Safe", "It has no rights on the server, gets no passwords or keys of yours, and opens nothing to the internet. The app reaches it through SSH.")
            row("eye", "What it knows", "The addresses it checks, and how to send you messages. They are stored on the server.")
            row("arrow.uturn.backward", "Undo", "You can remove it completely under Notifications.")
        }
        Section {} footer: { Hint("It cannot tell you when \(name) itself is down, so best choose a server other than your most important one. Installing needs administrator rights there; the app asks for a password if it has to.") }
    }
    private func row(_ symbol: String, _ title: String, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: symbol).foregroundStyle(.tint).frame(width: 22)
            VStack(alignment: .leading, spacing: 2) { Text(title).fontWeight(.medium); Text(text).font(.callout).foregroundStyle(Look.textSoft).fixedSize(horizontal: false, vertical: true) }
        }
    }
    @ViewBuilder private func progress(_ s: Monitors.InstallStep) -> some View {
        switch s {
        case .sending(let part): ProgressView(value: part) { Text("Copying the program…") }
        case .connecting: waiting("Logging in…")
        case .starting: waiting("Starting it…")
        case .signingIn: waiting("Connecting this device…")
        }
    }
    private func waiting(_ text: String) -> some View { HStack(spacing: 10) { ProgressView().controlSize(.small); Text(text) } }
    private func look() {
        problem = ""
        work = Task {
            do {
                let f = try await app.monitors.hub(on: host)
                (found, problem) = (f, f.problem.map(Words.sentence) ?? "")
            } catch { fail(error) }
        }
    }
    private func run(joins: Bool) {
        (problem, step) = ("", .connecting)
        work = Task {
            do {
                // Reports from the network can come late.
                let show: @MainActor (Monitors.InstallStep) -> Void = { s in if step != nil, step != .signingIn { step = s } }
                if joins { try await app.monitors.join(host, step: show) } else { try await app.monitors.install(on: host, step: show) }
                app.report(joins ? "This device is connected to the monitor" : "The monitor runs on \(app.library.host(host)?.value.title ?? "the server")")
                dismiss()
            } catch { fail(error) }
            step = nil
        }
    }
    private func fail(_ error: Error) {
        if error is CancellationError { return }
        if case CoreError.Cancelled = error { problem = "Without logging in this is not possible."; return }
        problem = Words.sentence(error.userText ?? "")
    }
}

private extension Channel.Kind {
    var symbol: String {
        switch self {
        case .push: "macbook.and.iphone"
        case .email: "envelope"
        case .telegram: "paperplane"
        case .slack, .discord: "number"
        case .ntfy: "megaphone"
        case .webhook: "link"
        }
    }
}

struct NotificationSettings: View {
    @Environment(AppModel.self) private var app
    @State private var edited: Channel?
    @State private var removed: Channel?
    @State private var leaves = false
    @State private var uninstalls = false
    @State private var hasUpdate = false
    var body: some View {
        @Bindable var hubs = app.hubs
        let m: Monitors = app.monitors
        let host = m.server.map { app.library.host($0)?.value.title ?? "a host that was deleted" }
        HStack(spacing: 14) {
            KindMark(symbol: "bell.badge", tone: hubs.notifies ? .ok : .none)
            VStack(alignment: .leading, spacing: 3) {
                Text("This Device").font(.headline)
                Text(host != nil ? "The app says so itself when something goes down or comes back, while it runs. To hear about it while the app is closed as well, add another way below. The easiest is ntfy, a free app for your phone." : "The app says so itself when something goes down or comes back, while it runs. To hear about it while the app is closed as well, open the hub in a browser on this device and turn on messages there. On an iPad or iPhone, first add that page to the Home Screen.").font(.callout).foregroundStyle(Look.textSoft).fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
            Toggle("This device", isOn: $hubs.notifies).labelsHidden()
        }
        .padding(16).raised()
        HStack {
            Text("Everyone Who Is Told").font(.headline)
            Spacer()
            Menu("Add Another Way", systemImage: "plus") { ForEach(Channel.Kind.allCases.filter { $0 != .push }, id: \.self) { k in Button(k.title, systemImage: k.symbol) { edited = Channel(k) } } }.menuIndicator(.hidden).fixedSize()
        }
        if let all = m.channels {
            if all.isEmpty { Text(host != nil ? "Nobody yet. Add ntfy, email, Telegram, Slack, Discord or a webhook." : "Nobody yet. Turn it on in a browser, or add email, Telegram, Slack, Discord, ntfy or a webhook.").foregroundStyle(Look.textFaint) }
            ForEach(all) { c in
                HStack(spacing: 14) {
                    KindMark(symbol: c.kind.symbol)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(c.name).fontWeight(.medium).lineLimit(1)
                        Text(c.problem.map { "The last message did not arrive: \($0)" } ?? (c.kind == .email ? c.to ?? "" : c.kind.title)).font(.caption).foregroundStyle(c.problem == nil ? Look.textFaint : Look.bad).lineLimit(2)
                    }
                    Spacer(minLength: 0)
                    WorkButton("Test") { try await m.test(c.id); app.report("A test message is on its way"); try? await m.refreshChannels() }
                    Toggle("Tell \(c.name)", isOn: Binding { c.on } set: { on in var n = c; n.on = on; app.attempt { [n] in try await m.save(n) } }).labelsHidden()
                    Menu {
                        if c.kind != .push { Button("Edit…", systemImage: "pencil") { edited = c } }
                        Button("Remove…", systemImage: "trash", role: .destructive) { removed = c }
                    } label: { Dots() }
                    .iconMenu().accessibilityLabel("More for \(c.name)")
                }
                .padding(12).raised()
            }
        } else if m.problem == nil { Loading("Asking the hub…") }
        Text("The hub has to send these on its own while you are away, so their passwords and tokens are stored there, readable to whoever controls that machine. Your vault is not.").font(.callout).foregroundStyle(Look.textFaint)
        HStack {
            Text("Hub").font(.headline)
            if let host { Text("On \(host), through SSH").font(.callout).foregroundStyle(Look.textSoft).lineLimit(1) } else { Text(m.hub?.absoluteString ?? "").font(.callout.monospaced()).foregroundStyle(Look.textSoft).textSelection(.enabled) }
            Spacer()
            if hasUpdate { Button("Update…") { m.installing = m.server } }
            if m.isUninstalling { ProgressView().controlSize(.small); Text("Removing…").foregroundStyle(Look.textSoft) } else if host != nil {
                Menu {
                    Button("Disconnect This Device…", systemImage: "xmark.circle") { leaves = true }
                    Button("Remove from the Server…", systemImage: "trash", role: .destructive) { uninstalls = true }
                } label: { Dots() }
                .iconMenu().accessibilityLabel("More for the hub")
            } else { Button("Disconnect…") { leaves = true } }
        }
        // Again after an update.
        .task(id: m.installing) { hasUpdate = await m.hasUpdate() }
        .confirmationDialog("Remove the monitor from \(host ?? "")?", isPresented: $uninstalls, titleVisibility: .visible) { Button("Remove", role: .destructive) { uninstall(m) } } message: { Text("Nothing is watched any more, and nobody is told. The list, its history and the ways to tell people are deleted. This cannot be undone.") }
        .confirmationDialog("Disconnect from the hub?", isPresented: $leaves, titleVisibility: .visible) { Button("Disconnect", role: .destructive) { Task { await m.disconnect() } } } message: { Text(host != nil ? "It goes on watching and telling the others. To connect this device again, choose the same server." : "It goes on watching and telling the others. To connect this device again you need its address with the key.") }
        .confirmationDialog("Stop telling “\(removed?.name ?? "")”?", isPresented: Binding { removed != nil } set: { if !$0 { removed = nil } }, titleVisibility: .visible) { Button("Remove", role: .destructive) { if let c = removed { app.attempt { try await m.remove(c) } } } } message: { Text("It gets no more messages.") }
        .sheet(item: $edited) { ChannelEditor(c: $0) }
    }
    private func uninstall(_ m: Monitors) {
        Task {
            do { try await m.uninstall(); app.report("The monitor is removed") } catch {
                guard let t = error.userText else { return }
                app.report("\(Words.sentence(t)). The monitor is still on the server. If you cannot reach it any more, choose Disconnect This Device instead.")
            }
        }
    }
}

private struct ChannelEditor: View {
    @State var c: Channel
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var busy = false
    var body: some View {
        Editor(title: c.kind.title, save: busy ? "Sending…" : "Save and Test", canSave: !busy && !c.name.isEmpty, height: c.kind == .email ? 560 : 380, action: save) {
            Section { FormField("Name", text: $c.name) }
            switch c.kind {
            case .push: EmptyView()
            case .email:
                Section { FormField("Send to", text: text(\.to), prompt: Text(verbatim: "me@example.com, you@example.com")).plainTyping(); FormField("From", text: text(\.from), prompt: Text(verbatim: "Hub <hub@example.com>")).plainTyping() }
                Section {
                    FormField("Mail server", text: text(\.host), prompt: Text("smtp.example.com")).plainTyping()
                    Picker("Encryption", selection: Binding { c.security ?? "tls" } set: { c.security = $0; c.port = ["tls": 465, "starttls": 587][$0] ?? 25 }) { Text("TLS").tag("tls"); Text("STARTTLS").tag("starttls"); Text("None").tag("none") }
                    FormField("Port", text: Binding { c.port.map(String.init) ?? "" } set: { c.port = Int($0) }).numberKeys()
                    FormField("Username", text: text(\.user)).plainTyping()
                    SecretField(title: "Password", text: text(\.password))
                } footer: { Hint("Gmail and iCloud need a password made for one app, not your normal one.") }
            case .telegram:
                Section { SecretField(title: "Bot token", text: text(\.token)) } footer: { Hint("Write to @BotFather in Telegram, send /newbot, and copy the token it gives you.") }
                Section { FormField("Chat", text: text(\.chat)).plainTyping() } footer: { Hint("Your numeric id, which @userinfobot tells you. Send your new bot a message first.") }
            case .slack, .discord:
                Section { SecretField(title: "Webhook address", text: text(\.url)) } footer: { Hint(c.kind == .slack ? "From an app with “Incoming Webhooks” in your workspace." : "Channel settings, Integrations, Webhooks.") }
            case .ntfy:
                Section { FormField("Topic address", text: text(\.url), prompt: Text(verbatim: "https://ntfy.sh/a-name-nobody-guesses")).plainTyping(); SecretField(title: "Token", text: text(\.token)) } footer: { Hint("Everyone who knows the topic can read it, unless your server asks for a token.") }
            case .webhook:
                Section { FormField("Address", text: text(\.url), prompt: Text(verbatim: "https://example.com/hook")).plainTyping() } footer: { Hint("Gets a POST with JSON: monitor, tone, title, text, at.") }
            }
        }
    }
    private func text(_ k: WritableKeyPath<Channel, String?>) -> Binding<String> { .init { c[keyPath: k] ?? "" } set: { c[keyPath: k] = $0 } }
    private func save() -> Bool {
        busy = true
        Task {
            do {
                c.id = try await app.monitors.save(c)
                // Whether it really works shows only when something is sent.
                try await app.monitors.test(c.id)
                app.report("A test message is on its way")
                dismiss()
            } catch { app.report(error) }
            busy = false
        }
        return false
    }
}

struct StatusPageSettings: View {
    @Environment(AppModel.self) private var app
    @State private var page: Monitors.StatusPage?
    var body: some View {
        ZStack {
            if let p = page, let all = app.monitors.list {
                GroupedForm {
                    Section {
                        Toggle("Show a status page to everyone", isOn: Binding { p.on } set: { page?.on = $0; save() })
                        if p.on, let u = app.monitors.statusAddress { Link(u.absoluteString, destination: u) }
                    } footer: { Hint("Anyone who can reach the hub sees the names you choose below and how they did in the last 90 days. No addresses, and not what went wrong.") }
                    Section { FormField("Title", text: Binding { p.title } set: { page?.title = $0 }, prompt: Text("Status")); FormField("Text above the list", text: Binding { p.text } set: { page?.text = $0 }, axis: .vertical).lineLimit(2...6) }
                    Section("Shown on the Page") {
                        if all.isEmpty { Text("There is no monitor yet.").foregroundStyle(Look.textFaint) }
                        ForEach(all) { m in Toggle(m.config.name, isOn: Binding { p.monitors.contains(m.id) } set: { if $0 { page?.monitors.append(m.id) } else { page?.monitors.removeAll { $0 == m.id } } }) }
                    }
                    Section { Button("Save", action: save).buttonStyle(.primary) }
                }
                // The page around it scrolls.
                .scrollDisabled(true).fixedSize(horizontal: false, vertical: true).frame(maxWidth: 680)
            } else { Loading("Asking the hub…") }
        }
        .task { do { page = try await app.monitors.statusPage() } catch { app.report(error) } }
    }
    private func save() {
        guard let page else { return }
        app.attempt { try await app.monitors.save(page); app.report(page.on ? "The status page is up to date" : "The status page is off") }
    }
}
