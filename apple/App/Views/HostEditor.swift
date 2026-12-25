import AppLogic
import SwiftUI

struct HostEditor: View {
    @State var entry: HostEntry
    @Environment(AppModel.self) private var app
    /// The settings of the Mac have a window of their own without one.
    @Environment(WindowModel.self) private var window: WindowModel?
    @Environment(\.dismiss) private var dismiss
    @State private var newTag = ""
    @State private var ownLogin = blankLogin
    @State private var hasOwnLogin = false
    private static let blankLogin = CredentialOverride(username: nil, password: nil, keyId: nil, identityId: nil)

    var body: some View {
        let isNew = entry.id.isEmpty
        let canEdit = app.library.canEdit(entry.vaultId)
        let shared = app.library.vault(entry.vaultId)?.kind == .shared
        let isReady = !entry.value.address.trimmingCharacters(in: .whitespaces).isEmpty || entry.value.serialDevice != nil
        Editor(
            title: isNew ? "New Host" : entry.value.title, canSave: isReady || !canEdit, width: 540, height: 640,
            also: isNew ? .init(title: "Save and Connect", isEnabled: isReady, run: connect) : nil, action: { save() != nil }
        ) {
            Group {
                Section {
                    if entry.value.settings.protocol != .serial { FormField("Address", text: $entry.value.address, prompt: Text("example.com or 192.0.2.1")).plainTyping().accessibilityIdentifier("host-address") }
                    FormField("Name", text: $entry.value.label, prompt: Text("Optional")).accessibilityIdentifier("host-name")
                    let groups = app.library.groups.filter { $0.vaultId == entry.vaultId }
                    if !groups.isEmpty {
                        Picker("Group", selection: $entry.value.groupId) {
                            Text("None").tag(String?.none)
                            ForEach(groups) { g in Text((app.library.path(to: g.id).map(\.value.label)).joined(separator: " / ")).tag(String?.some(g.id)) }
                        }
                    }
                    if isNew { VaultPicker(vault: $entry.vaultId) }
                }
                if entry.value.settings.protocol == .serial { SerialFields(host: $entry.value) }
                LoginFields(settings: $entry.value.settings, inherited: inherited, sources: sources, vault: entry.vaultId)
            }
            .disabled(!canEdit)
            if shared {
                Section {
                    Toggle("Use my own login", isOn: $hasOwnLogin)
                    if hasOwnLogin {
                        FormField("User name", text: $ownLogin.username.text).plainTyping()
                        SecretField(title: "Password", text: $ownLogin.password.text)
                        KeyPicker(title: "Key", key: $ownLogin.keyId, vault: personal)
                    }
                } footer: { Hint("Stays in your personal vault. Others in the shared vault do not see it.") }
            }
            MoreOptions(isUsed: !entry.value.tags.isEmpty || !entry.value.notes.isEmpty || entry.value.settings.hasOptions) {
                ConnectionOptions(settings: $entry.value.settings, inherited: inherited, vault: entry.vaultId, me: entry.id) {
                    Fold("Tags and Notes", symbol: "tag", summary: entry.value.tags.isEmpty ? entry.value.notes.components(separatedBy: .newlines)[0] : entry.value.tags.joined(separator: ", ")) { tagsAndNotes }
                }
                .disabled(!canEdit)
                if !isNew, canEdit, entry.value.icon != nil {
                    Section { Button("Find Out the System Again") { app.change([.host]) { try app.core.forgetSystem(hostId: entry.id) }; entry.value.icon = nil } }
                }
            }
        }
        .onAppear { if !isNew, let o = try? app.core.ownLogin(hostId: entry.id) { (ownLogin, hasOwnLogin) = (o, true) } }
    }
    @ViewBuilder private var tagsAndNotes: some View {
        if !entry.value.tags.isEmpty {
            Flow { ForEach(entry.value.tags, id: \.self) { t in Button { entry.value.tags.removeAll { $0 == t } } label: { TagLabel(text: t + "  ✕") }.buttonStyle(.plain).accessibilityLabel("Remove \(t)") } }
        }
        HStack {
            TextField("Add a tag", text: $newTag).plainTyping().onSubmit(addTag)
            let known = app.library.tags.filter { !entry.value.tags.contains($0) }
            if !known.isEmpty { Menu { ForEach(known, id: \.self) { t in Button(t) { entry.value.tags.append(t) } } } label: { Image(systemName: "tag") }.iconMenu().accessibilityLabel("Known tags") }
        }
        FormField("Notes", text: $entry.value.notes, prompt: Text("Optional"), axis: .vertical).lineLimit(2...8)
    }
    private func connect() {
        guard let id = save() else { return }
        dismiss()
        window?.openHost(id)
    }
    private var effective: Effective? {
        var h = entry.value
        h.settings = blankHost().settings
        return try? app.core.effectiveSettings(host: h)
    }
    private var inherited: ConnectionSettings { effective?.settings ?? blankHost().settings }
    private var sources: [String: String] {
        Dictionary((effective?.sources ?? []).compactMap { s in s.groupId.flatMap { app.library.group($0)?.value.label }.map { (s.setting, $0) } }) { a, _ in a }
    }
    private func addTag() {
        let t = newTag.trimmingCharacters(in: .whitespaces)
        if !t.isEmpty, !entry.value.tags.contains(t) { entry.value.tags.append(t) }
        newTag = ""
    }
    /// Returns the id, or nothing if it could not be saved.
    private func save() -> String? {
        addTag()
        entry.value.address = entry.value.address.trimmingCharacters(in: .whitespaces)
        return app.attempt {
            var id = entry.id
            if app.library.canEdit(entry.vaultId) { id = try app.core.saveHost(vaultId: entry.vaultId, id: id.isEmpty ? nil : id, value: entry.value) }
            if app.library.vault(entry.vaultId)?.kind == .shared { try app.core.setOwnLogin(hostId: id, login: hasOwnLogin ? ownLogin : nil) }
            app.library.refresh([.host])
            return id
        }
    }
}

struct GroupEditor: View {
    @State var entry: GroupEntry
    @Environment(AppModel.self) private var app
    var body: some View {
        Editor(title: entry.id.isEmpty ? "New Group" : entry.value.label, canSave: !entry.value.label.isEmpty, width: 560, height: 640) {
            app.attempt { _ = try app.core.saveGroup(vaultId: entry.vaultId, id: entry.id.isEmpty ? nil : entry.id, value: entry.value) } != nil
        } content: {
            Section {
                FormField("Name", text: $entry.value.label)
                Picker("Inside", selection: $entry.value.parentId) {
                    Text("Top level").tag(String?.none)
                    ForEach(app.library.groups.filter { $0.vaultId == entry.vaultId && $0.id != entry.id && app.library.canMove(group: entry.id, into: $0.id) }) { g in Text(app.library.path(to: g.id).map(\.value.label).joined(separator: " / ")).tag(String?.some(g.id)) }
                }
                if entry.id.isEmpty, entry.value.parentId == nil { VaultPicker(vault: $entry.vaultId) }
            } footer: { Hint("Everything set below applies to all hosts in this group, unless a host has its own setting.") }
            LoginFields(settings: $entry.value.settings, inherited: blankHost().settings, sources: [:], vault: entry.vaultId)
            MoreOptions(isUsed: entry.value.settings.hasOptions) {
                ConnectionOptions(settings: $entry.value.settings, inherited: blankHost().settings, vault: entry.vaultId, me: "") {}
            }
        }
    }
}

struct SerialFields: View {
    @Binding var host: SavedHost
    @State private var ports: [String] = []
    var body: some View {
        let s = Binding { host.serial ?? SerialSettings(baudRate: 9600, dataBits: 8, stopBits: 1, parity: "none", flowControl: "none") } set: { host.serial = $0 }
        Section("Serial Port") {
            Picker("Port", selection: $host.serialDevice) {
                Text("Choose").tag(String?.none)
                ForEach(Set(ports + [host.serialDevice].compactMap { $0 }).sorted(), id: \.self) { Text($0).tag(String?.some($0)) }
            }
            Picker("Speed", selection: s.baudRate) { ForEach([UInt32](arrayLiteral: 1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600), id: \.self) { Text(String($0)).tag($0) } }
            Picker("Data bits", selection: s.dataBits) { ForEach([UInt8](5...8), id: \.self) { Text(String($0)).tag($0) } }
            Picker("Stop bits", selection: s.stopBits) { Text("1").tag(UInt8(1)); Text("2").tag(UInt8(2)) }
            Picker("Parity", selection: s.parity) { ForEach(["none", "even", "odd"], id: \.self) { Text($0.capitalized).tag($0) } }
            Picker("Flow control", selection: s.flowControl) { Text("None").tag("none"); Text("Hardware").tag("hardware"); Text("Software").tag("software") }
        }
        .onAppear { ports = serialPorts() }
    }
}

struct KeyPicker: View {
    let title: String
    @Binding var key: String?
    let vault: String
    var none = "None"
    @Environment(AppModel.self) private var app
    var body: some View {
        Picker(title, selection: $key) {
            Text(none).tag(String?.none)
            ForEach(app.library.keys.filter { $0.vaultId == vault }) { k in Text(k.value.label).tag(String?.some(k.id)) }
        }
    }
}

private func hint(_ t: String?, _ fallback: String = "Optional") -> Text { Text(t.flatMap { $0.isEmpty ? nil : $0 } ?? fallback) }

/// How to log in. Used for hosts and groups; empty fields take what `inherited` says.
private struct LoginFields: View {
    @Binding var settings: ConnectionSettings
    let inherited: ConnectionSettings
    let sources: [String: String]
    let vault: String
    @Environment(AppModel.self) private var app

    var body: some View {
        let kind = settings.protocol ?? inherited.protocol ?? .ssh
        if kind != .serial, kind != .local {
            Section {
                if kind == .telnet {
                    FormField("Port", text: $settings.telnetPort.text, prompt: hint(inherited.telnetPort.map(String.init), "23")).numberKeys()
                    FormField("User name", text: $settings.telnetUsername.text, prompt: hint(inherited.telnetUsername)).plainTyping()
                    SecretField(title: "Password", text: $settings.telnetPassword.text)
                } else {
                    FormField("Port", text: $settings.port.text, prompt: hint(inherited.port.map(String.init), "22")).numberKeys().accessibilityIdentifier("host-port")
                    let identities = app.library.identities.filter { $0.vaultId == vault }
                    if !identities.isEmpty || settings.identityId != nil {
                        Picker("Identity", selection: $settings.identityId) {
                            Text("None").tag(String?.none)
                            ForEach(identities) { i in Text(i.value.label).tag(String?.some(i.id)) }
                        }
                    }
                    if settings.identityId == nil {
                        FormField("User name", text: $settings.username.text, prompt: hint(inherited.username, "Asked when connecting")).plainTyping().accessibilityIdentifier("host-user")
                        SecretField(title: "Password", text: $settings.password.text, prompt: inherited.password.map { _ in "From the group" } ?? "Asked when needed")
                        KeyPicker(title: "Key", key: $settings.keyId, vault: vault, none: inherited.keyId.flatMap { k in app.library.keys.first { $0.id == k }?.value.label }.map { "Default (\($0))" } ?? "None")
                    }
                }
            } header: { Text(ConnectionOptions<EmptyView>.name(kind)) } footer: {
                let from = Set(sources.values).sorted()
                if !from.isEmpty { Text("Empty fields use the settings of " + from.joined(separator: ", ") + ".") }
            }
        }
    }
}
extension ConnectionSettings {
    fileprivate var hasOptions: Bool {
        var s = self
        (s.port, s.identityId, s.username, s.password, s.keyId) = (nil, nil, nil, nil, nil)
        (s.telnetPort, s.telnetUsername, s.telnetPassword) = (nil, nil, nil)
        return s != blankHost().settings
    }
}

private struct ConnectionOptions<First: View>: View {
    @Binding var settings: ConnectionSettings
    let inherited: ConnectionSettings
    let vault: String
    let me: String
    @ViewBuilder let first: First
    @Environment(AppModel.self) private var app

    var body: some View {
        let kind = settings.protocol ?? inherited.protocol ?? .ssh
        Section {
            Picker("Protocol", selection: $settings.protocol) {
                Text("Default (\(Self.name(inherited.protocol ?? .ssh)))").tag(HostProtocol?.none)
                ForEach(protocols, id: \.self) { Text(Self.name($0)).tag(HostProtocol?.some($0)) }
            }
            first
            if kind == .ssh || kind == .mosh {
                Fold("Jump Hosts and Proxy", symbol: "point.topleft.down.to.point.bottomright.curvepath", summary: routeSummary) { route }
                Fold("After Logging In", symbol: "play", summary: startSummary) { start }
            }
            Fold("Look", symbol: "paintpalette", summary: lookSummary) { look }
            Fold("Advanced", symbol: "slider.horizontal.3", summary: advancedSummary) { advanced(kind) }
        }
    }
    private var routeSummary: String {
        let hops = settings.jumpHostIds?.compactMap { app.library.host($0)?.value.title } ?? []
        return hops.isEmpty ? settings.proxyKind == .socks5 ? "SOCKS5" : settings.proxyKind == .http ? "HTTP" : "" : hops.joined(separator: " → ")
    }
    private var startSummary: String {
        settings.startupSnippetId.flatMap { s in app.library.snippets.first { $0.id == s }?.value.label } ?? settings.startupCommand ?? settings.agentCommand ?? settings.tmuxSession.map { "tmux: \($0)" } ?? ""
    }
    private var lookSummary: String {
        let theme = settings.themeId.map { t in app.library.themes.first { $0.id == t }?.value.name ?? t }
        return [colorChoices.first { $0.1 == settings.colorTag }?.0, theme, settings.fontName].compactMap { $0 }.joined(separator: ", ")
    }
    private var advancedSummary: String {
        let choices = [settings.autoReconnect, settings.postQuantum, settings.legacyAlgorithms, settings.compression, settings.detectOs, settings.shellIntegration, settings.recordSessions].filter { $0 != nil }.count
        let texts = [settings.moshCommand, settings.moshPorts, settings.sftpPath, settings.termType, settings.charset].filter { $0 != nil }.count
        let n = choices + texts + (settings.keepaliveSecs == nil ? 0 : 1) + (settings.connectTimeoutSecs == nil ? 0 : 1)
        return n == 0 ? "" : "\(n) changed"
    }
    @ViewBuilder private func advanced(_ kind: HostProtocol) -> some View {
        if kind == .ssh || kind == .mosh {
            if kind == .mosh {
                FormField("mosh-server command", text: $settings.moshCommand.text, prompt: hint(inherited.moshCommand, "mosh-server")).plainTyping()
                FormField("UDP ports", text: $settings.moshPorts.text, prompt: hint(inherited.moshPorts, "60000:61000")).plainTyping()
            }
            choice("Connect again by itself", \.autoReconnect, true)
            choice("Post-quantum key exchange", \.postQuantum, true)
            choice("Old, weak algorithms", \.legacyAlgorithms, false)
            choice("Compression", \.compression, false)
            choice("Find out the server's system", \.detectOs, true)
            FormField("Keep-alive (seconds)", text: $settings.keepaliveSecs.text, prompt: hint(inherited.keepaliveSecs.map(String.init), "Default")).numberKeys()
            FormField("Timeout (seconds)", text: $settings.connectTimeoutSecs.text, prompt: hint(inherited.connectTimeoutSecs.map(String.init), "Default")).numberKeys()
            FormField("Start folder for files", text: $settings.sftpPath.text, prompt: hint(inherited.sftpPath, "Home folder")).plainTyping()
        }
        choice("Shell integration", \.shellIntegration, true)
        choice("Save session logs", \.recordSessions, true)
        FormField("Terminal type", text: $settings.termType.text, prompt: hint(inherited.termType, "xterm-256color")).plainTyping()
        FormField("Character set", text: $settings.charset.text, prompt: hint(inherited.charset, "UTF-8")).plainTyping()
    }
    private var protocols: [HostProtocol] {
        #if os(macOS)
        [.ssh, .mosh, .telnet, .serial]
        #else
        [.ssh, .mosh, .telnet]
        #endif
    }
    static func name(_ p: HostProtocol) -> String {
        switch p {
        case .ssh: "SSH"
        case .mosh: "Mosh"
        case .telnet: "Telnet"
        case .serial: "Serial"
        case .local: "Local"
        }
    }
    private func choice(_ title: String, _ path: WritableKeyPath<ConnectionSettings, Bool?>, _ fallback: Bool) -> some View {
        Picker(title, selection: $settings[dynamicMember: path]) {
            Text("Default (\(inherited[keyPath: path] ?? fallback ? "On" : "Off"))").tag(Bool?.none)
            Text("On").tag(Bool?.some(true))
            Text("Off").tag(Bool?.some(false))
        }
    }
    @ViewBuilder private var route: some View {
        let hops = settings.jumpHostIds ?? []
        ForEach(Array(hops.enumerated()), id: \.offset) { i, id in
            HStack {
                Text("\(i + 1). \(app.library.host(id)?.value.title ?? "Deleted host")")
                Spacer()
                if i > 0 { Button { settings.jumpHostIds?.swapAt(i, i - 1) } label: { Image(systemName: "arrow.up") }.accessibilityLabel("Earlier") }
                Button { settings.jumpHostIds?.remove(at: i); if settings.jumpHostIds?.isEmpty == true { settings.jumpHostIds = nil } } label: { Image(systemName: "minus.circle") }.accessibilityLabel("Remove")
            }
            .buttonStyle(.borderless)
        }
        Menu(hops.isEmpty ? "Go through another host…" : "Add another hop…") {
            ForEach(app.library.hosts.filter { $0.id != me && !hops.contains($0.id) && ($0.vaultId == vault || vault == personal) }) { h in Button(h.value.title) { settings.jumpHostIds = hops + [h.id] } }
        }
        if hops.isEmpty, let j = inherited.jumpHostIds, !j.isEmpty { Text("From the group: " + j.compactMap { app.library.host($0)?.value.title }.joined(separator: " → ")).foregroundStyle(.secondary) }
        Picker("Proxy", selection: $settings.proxyKind) { Text("Default").tag(ProxyKind?.none); Text("SOCKS5").tag(ProxyKind?.some(.socks5)); Text("HTTP").tag(ProxyKind?.some(.http)) }
        if settings.proxyKind != nil {
            FormField("Proxy address", text: Binding { settings.proxyHost ?? "" } set: { settings.proxyHost = $0 }, prompt: Text("Empty: no proxy")).plainTyping()
            FormField("Proxy port", text: $settings.proxyPort.text, prompt: Text("1080")).numberKeys()
            FormField("Proxy user", text: $settings.proxyUsername.text, prompt: Text("Optional")).plainTyping()
            SecretField(title: "Proxy password", text: $settings.proxyPassword.text)
        }
        choice("Let the server use my keys (agent forwarding)", \.agentForwarding, false)
        if settings.agentForwarding ?? inherited.agentForwarding ?? false {
            let mine = app.library.keys.filter { $0.vaultId == vault }
            ForEach(mine) { k in
                Toggle(k.value.label, isOn: Binding { settings.agentKeyIds?.contains(k.id) ?? false } set: { on in
                    var l = settings.agentKeyIds ?? []
                    if on { l.append(k.id) } else { l.removeAll { $0 == k.id } }
                    settings.agentKeyIds = l.isEmpty ? nil : l
                })
            }
        }
    }
    @ViewBuilder private var start: some View {
        Picker("Run snippet", selection: $settings.startupSnippetId) {
            Text(inherited.startupSnippetId.flatMap { s in app.library.snippets.first { $0.id == s }?.value.label }.map { "Default (\($0))" } ?? "None").tag(String?.none)
            ForEach(app.library.snippets.filter { $0.vaultId == vault }) { s in Text(s.value.label).tag(String?.some(s.id)) }
        }
        FormField("Run command", text: $settings.startupCommand.text, prompt: hint(inherited.startupCommand)).plainTyping()
        FormField("Keep running in tmux session", text: $settings.tmuxSession.text, prompt: hint(inherited.tmuxSession, "Off")).plainTyping()
        HStack {
            FormField("Start coding agent", text: $settings.agentCommand.text, prompt: hint(inherited.agentCommand, "Off")).plainTyping()
            Menu { ForEach(["claude", "codex", "gemini", "opencode"], id: \.self) { a in Button(a) { settings.agentCommand = a } } } label: { Image(systemName: "chevron.down") }.iconMenu().accessibilityLabel("Known agents")
        }
        let env = settings.env ?? []
        ForEach(env.indices, id: \.self) { i in
            HStack {
                TextField("Variable", text: Binding { settings.env?[safe: i]?.name ?? "" } set: { settings.env?[i].name = $0 }).plainTyping()
                TextField("Value", text: Binding { settings.env?[safe: i]?.value ?? "" } set: { settings.env?[i].value = $0 }).plainTyping()
                Button { settings.env?.remove(at: i); if settings.env?.isEmpty == true { settings.env = nil } } label: { Image(systemName: "minus.circle") }.buttonStyle(.borderless).accessibilityLabel("Remove")
            }
        }
        Button("Add Environment Variable") { settings.env = env + [.init(name: "", value: "")] }
    }
    @ViewBuilder private var look: some View {
        ColorRow(title: "Colour", color: $settings.colorTag)
        Picker("Theme", selection: $settings.themeId) {
            Text("Default").tag(String?.none)
            ForEach(app.builtin, id: \.name) { Text($0.name).tag(String?.some($0.name)) }
            ForEach(app.library.themes) { Text($0.value.name).tag(String?.some($0.id)) }
        }
        Picker("Font", selection: $settings.fontName) { Text("Default").tag(String?.none); ForEach(Fonts.shared.names, id: \.self) { Text($0).tag(String?.some($0)) } }
        Picker("Text size", selection: $settings.fontSize) { Text("Default").tag(Double?.none); ForEach(8...32, id: \.self) { Text("\($0)").tag(Double?.some(Double($0))) } }
        Picker("Cursor", selection: $settings.cursorStyle) { Text("Default").tag(CursorStyle?.none); Text("Block").tag(CursorStyle?.some(.block)); Text("Bar").tag(CursorStyle?.some(.bar)); Text("Underline").tag(CursorStyle?.some(.underline)) }
    }
}
extension Array { subscript(safe i: Int) -> Element? { indices.contains(i) ? self[i] : nil } }
