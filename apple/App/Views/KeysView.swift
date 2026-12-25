import AppLogic
import SwiftUI
import UniformTypeIdentifiers

struct KeysView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.horizontalSizeClass) private var size
    @State private var search = ""
    @State private var key: KeyEntry?
    @State private var identity: IdentityEntry?
    @State private var makes = false
    @State private var installs: KeyEntry?
    @State private var shows: KeyEntry?
    @State private var directory = false
    @State private var deleting: (id: String, vault: String, name: String, tag: String?)?

    private func fits(_ t: String) -> Bool { search.isEmpty || t.localizedCaseInsensitiveContains(search) }
    var body: some View {
        let lib = app.library
        ZStack {
            if lib.keys.isEmpty, lib.identities.isEmpty {
                Nothing(title: "No Keys", symbol: "key", text: "Keys are safer than passwords. Generate one here and put it on your servers.", button: "Generate Key…") { makes = true }
            } else {
                let users = users()
                Page {
                    let keys = lib.keys.filter { fits($0.value.label) }, identities = lib.identities.filter { fits($0.value.label + $0.value.username) }
                    if keys.isEmpty, identities.isEmpty { Nothing(title: "Nothing Found", symbol: "magnifyingglass", text: "No key or identity has this name.").frame(minHeight: 260) }
                    if !keys.isEmpty {
                        Heading("Keys", keys.count)
                        Cards {
                            ForEach(keys) { k in
                                ItemCard(title: k.value.label, detail: detail(k.value, users[k.id] ?? 0)) { shows = k } mark: { Badge(color: color(k.value), size: Look.icon) { Image(systemName: symbol(k.value)) } } extra: {} items: {
                                    Button("Show…", systemImage: "eye") { shows = k }
                                    Button("Copy Public Key", systemImage: "doc.on.doc") { Clipboard.text = k.value.publicKey }
                                    Button("Put on a Host…", systemImage: "arrow.up.to.line") { installs = k }
                                    Button("Edit…", systemImage: "pencil") { key = k }
                                    if k.value.storage == .vault { VaultMoves(ids: [k.id], from: k.vaultId) }
                                    Divider()
                                    Button("Delete…", systemImage: "trash", role: .destructive) { deleting = (k.id, k.vaultId, k.value.label, k.value.enclaveTag) }
                                }
                            }
                        }
                    }
                    if !identities.isEmpty {
                        Heading("Identities", identities.count)
                        Cards {
                            ForEach(identities) { i in
                                ItemCard(title: i.value.label, detail: [i.value.username, i.value.password == nil ? "" : "password", i.value.keyId.flatMap { k in lib.keys.first { $0.id == k }?.value.label } ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")) { identity = i } mark: { Badge(color: "#5D6480", size: Look.icon) { Image(systemName: "person.fill") } } extra: {} items: {
                                    Button("Edit…", systemImage: "pencil") { identity = i }
                                    VaultMoves(ids: [i.id], from: i.vaultId)
                                    Divider()
                                    Button("Delete…", systemImage: "trash", role: .destructive) { deleting = (i.id, i.vaultId, i.value.label, nil) }
                                }
                            }
                        }
                    } else if search.isEmpty {
                        Heading("Identities")
                        let line = size == .compact ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12)) : AnyLayout(HStackLayout(spacing: 12))
                        line {
                            KindMark(symbol: "person.crop.circle", size: Look.icon)
                            Text("A user name with its password or key that several hosts share. Change it once, and it changes everywhere.").foregroundStyle(Look.textSoft).fixedSize(horizontal: false, vertical: true)
                            if size != .compact { Spacer(minLength: 0) }
                            Button("New Identity…") { newIdentity() }.buttonStyle(.bordered)
                        }
                        .padding(12).frame(maxWidth: .infinity, alignment: .leading).raised()
                    }
                }
            }
        }
        .navigationTitle(HomeSection.keys.title)
        .toolbar {
            if app.account.signedIn { BarItem { BarButton(title: "Public Key Page", symbol: "globe") { directory = true } } }
            if size == .compact {
                ToolbarItem(placement: .primaryAction) {
                    BarMenu(title: "New", symbol: "plus") {
                        Button("New Key…", systemImage: "key") { makes = true }
                        Button("Import Key…", systemImage: "square.and.arrow.down") { importKey() }
                        Button("New Identity…", systemImage: "person.crop.circle") { newIdentity() }
                    }
                }
            } else {
                BarItem { BarMenu(title: "More", symbol: "ellipsis") { Button("New Identity…", systemImage: "person.crop.circle") { newIdentity() } } }
                BarItem { BarButton(title: "Import", symbol: "square.and.arrow.down") { importKey() } }
                BarItem { BarButton(title: "New Key", symbol: "plus", isMain: true) { makes = true } }
            }
        }
        .searches($search)
        .sheet(item: $key) { KeyEditor(entry: $0) }
        .sheet(item: $identity) { IdentityEditor(entry: $0) }
        .sheet(item: $shows) { KeyDetails(entry: $0) }
        .sheet(item: $installs) { InstallKeyView(entry: $0) }
        .sheet(isPresented: $makes) { MakeKeyView() }
        .sheet(isPresented: $directory) { KeyDirectoryView() }
        .confirmationDialog("Delete “\(deleting?.name ?? "")”?", isPresented: Binding { deleting != nil } set: { if !$0 { deleting = nil } }, titleVisibility: .visible) {
            Button("Delete", role: .destructive) {
                guard let d = deleting else { return }
                app.change([.key, .identity, .host]) {
                    try app.core.delete(vaultId: d.vault, id: d.id, withContents: false)
                    if let t = d.tag { EnclaveKeys.remove(t) }
                }
            }
        } message: { Text("Hosts that use it will ask for a login. A deleted key cannot be brought back without a backup.") }
    }
    private func importKey() { key = .init(vaultId: personal, id: "", value: blankKey()) }
    private func newIdentity() { identity = .init(vaultId: personal, id: "", value: blankIdentity()) }
    private func users() -> [String: Int] {
        var n: [String: Int] = [:]
        for h in app.library.hosts {
            let s = (try? app.core.effectiveSettings(host: h.value).settings) ?? h.value.settings
            if let i = s.identityId { n[i, default: 0] += 1 }
            if let k = s.keyId ?? app.library.identities.first(where: { $0.id == s.identityId })?.value.keyId { n[k, default: 0] += 1 }
        }
        return n
    }
    private func symbol(_ k: SshKey) -> String { k.storage == .secureEnclave ? "touchid" : k.storage == .securityKey ? "key.radiowaves.forward.fill" : "key.fill" }
    private func color(_ k: SshKey) -> String { k.storage == .secureEnclave ? "#2C7D5A" : k.storage == .securityKey ? "#A8571B" : "#2F5FA8" }
    private func type(_ a: String) -> String {
        if a.contains("mldsa") || a.contains("ml-dsa") { return "ML-DSA + Ed25519" }
        if a.contains("ed25519") { return "Ed25519" }
        if let bits = a.split(separator: "nistp").last, a.contains("nistp") { return "ECDSA P-\(bits.prefix(3))" }
        return a.contains("rsa") ? "RSA" : a
    }
    private func detail(_ k: SshKey, _ users: Int) -> String {
        [type(k.algorithm), users == 0 ? "not used" : Words.count(users, "host"), k.storage == .secureEnclave ? (k.deviceId == app.core.deviceId() ? "in this device’s Secure Enclave" : "in another device’s Secure Enclave") : k.storage == .securityKey ? "on a security key" : "", k.certificate == nil ? "" : "with certificate"].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

private struct MakeKeyView: View {
    enum Kind: Hashable { case ed25519, enclave, usb, usbNist, p256, p384, p521, rsa3072, rsa4096, hybrid }
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var vault = personal
    @State private var label = ""
    @State private var kind = Kind.ed25519
    @State private var passphrase = ""
    @State private var confirm = true
    @State private var busy = false
    var body: some View {
        Editor(title: "Generate Key", save: busy ? "Working…" : "Generate", canSave: !label.isEmpty && !busy, height: 520, action: make) {
            Section {
                FormField("Name", text: $label, prompt: Text("My key"))
                Picker("Type", selection: $kind) {
                    Text("Ed25519 (recommended)").tag(Kind.ed25519)
                    if EnclaveKeys.isAvailable { Text("Secure Enclave of this device").tag(Kind.enclave) }
                    #if os(macOS)
                    Text("Security key, Ed25519").tag(Kind.usb)
                    Text("Security key, NIST P-256").tag(Kind.usbNist)
                    #endif
                    Text("ECDSA P-256").tag(Kind.p256); Text("ECDSA P-384").tag(Kind.p384); Text("ECDSA P-521").tag(Kind.p521)
                    Text("RSA 3072").tag(Kind.rsa3072); Text("RSA 4096").tag(Kind.rsa4096)
                    Text("ML-DSA-44 + Ed25519 (post-quantum)").tag(Kind.hybrid)
                }
                if kind != .enclave { VaultPicker(vault: $vault) }
            } footer: { Hint(note) }
            if isDevice { Toggle(kind == .enclave ? "Confirm every use with Touch ID, Face ID or passcode" : "Ask for the PIN every time", isOn: $confirm) } else {
                MoreOptions {
                    Section { SecretField(title: "Passphrase", text: $passphrase, prompt: "Optional") } footer: { Hint("The vault is encrypted anyway. A passphrase protects the key in addition when you export it.") }
                }
            }
        }
    }
    private var isDevice: Bool { kind == .enclave || kind == .usb || kind == .usbNist }
    private var note: String {
        switch kind {
        case .enclave: "The key can never leave this device. It cannot be backed up or used on your other devices, so give each device its own."
        case .usb, .usbNist: "The key stays on the security key; you touch it to log in. The server needs OpenSSH 8.2 or newer."
        case .hybrid: "Holds out against quantum computers, but only very new servers know it."
        case .rsa3072, .rsa4096: "For old servers that know nothing better."
        default: ""
        }
    }
    private func make() -> Bool {
        busy = true
        Task {
            defer { busy = false }
            do {
                var k = blankKey()
                let comment = label
                switch kind {
                case .enclave:
                    k = try EnclaveKeys.make(label: label, biometrics: confirm, comment: comment)
                    k.deviceId = app.core.deviceId()
                case .usb, .usbNist:
                    #if os(macOS)
                    let i = try await SecurityKeys.shared.make(ed25519: kind == .usb, name: String(label.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }), pin: confirm, comment: comment)
                    (k.algorithm, k.publicKey, k.privateKey, k.storage, k.requireBiometrics) = (i.algorithm, i.publicKey, i.privateKey, .securityKey, confirm)
                    #endif
                default:
                    let t: KeyType = switch kind {
                    case .p256: .ecdsaP256
                    case .p384: .ecdsaP384
                    case .p521: .ecdsaP521
                    case .rsa3072: .rsa(bits: 3072)
                    case .rsa4096: .rsa(bits: 4096)
                    case .hybrid: .mlDsa44Ed25519
                    default: .ed25519
                    }
                    let p = passphrase.isEmpty ? nil : passphrase
                    // Large RSA keys take a while.
                    let i = try await Task.detached { try generateKey(kind: t, comment: comment, passphrase: p) }.value
                    (k.algorithm, k.publicKey, k.privateKey, k.passphrase) = (i.algorithm, i.publicKey, i.privateKey, p)
                }
                k.label = label
                _ = try app.core.saveKey(vaultId: kind == .enclave ? personal : vault, id: nil, value: k)
                app.library.refresh([.key])
                dismiss()
            } catch { app.report(error) }
        }
        return false
    }
}

private struct KeyEditor: View {
    @State var entry: KeyEntry
    @Environment(AppModel.self) private var app
    @State private var picks = false
    @State private var picksCertificate = false
    @State private var target = false
    var body: some View {
        let isNew = entry.id.isEmpty
        Editor(title: isNew ? "Import Key" : entry.value.label, canSave: !isNew || entry.value.privateKey?.isEmpty == false, action: save) {
            Section {
                FormField("Name", text: $entry.value.label)
                if isNew { VaultPicker(vault: $entry.vaultId) }
            }
            if isNew {
                Section {
                    TextEditor(text: $entry.value.privateKey.text).font(.callout.monospaced()).frame(minHeight: 130).plainTyping().overlay { if target { DropHint(text: "Drop the key file") } }
                        .dropDestination(for: URL.self) { u, _ in u.first.map(read) != nil } isTargeted: { target = $0 }
                    Button("Choose File…") { picks = true }
                } header: { Text("Private Key") } footer: { Hint("OpenSSH, PEM, PKCS#8 and PuTTY (.ppk) files. Paste, drop or choose one.") }
            }
            if entry.value.storage == .vault, entry.value.privateKey.map({ keyNeedsPassphrase(text: $0) }) == true { SecretField(title: "Passphrase", text: $entry.value.passphrase.text, prompt: "Empty: asked when connecting") }
            MoreOptions(isUsed: entry.value.certificate != nil) {
                Section {
                    FormField("Certificate", text: $entry.value.certificate.text, axis: .vertical).font(.callout.monospaced()).lineLimit(2...5).plainTyping()
                    Button("Choose Certificate…") { picksCertificate = true }
                } header: { Text("Certificate") } footer: { Hint("Optional, signed by your organisation (…-cert.pub).") }
            }
        }
        .fileImporter(isPresented: $picks, allowedContentTypes: [.item]) { if case .success(let u) = $0 { read(u) } }
        .background { Color.clear.fileImporter(isPresented: $picksCertificate, allowedContentTypes: [.item]) { if case .success(let u) = $0 { app.attempt { entry.value.certificate = String(decoding: try u.contents(), as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines) } } } }
    }
    private func read(_ u: URL) {
        app.attempt {
            entry.value.privateKey = String(decoding: try u.contents(), as: UTF8.self)
            if entry.value.label.isEmpty { entry.value.label = u.lastPathComponent }
        }
    }
    private func save() -> Bool {
        app.attempt { () -> Void in
            if entry.id.isEmpty, let text = entry.value.privateKey {
                let i = try inspectKey(text: text, passphrase: entry.value.passphrase)
                (entry.value.algorithm, entry.value.publicKey, entry.value.privateKey) = (i.algorithm, i.publicKey, i.privateKey)
                if entry.value.label.isEmpty { entry.value.label = i.comment.isEmpty ? i.algorithm : i.comment }
            }
            if let c = entry.value.certificate { _ = try inspectCertificate(certificate: c, publicKey: entry.value.publicKey) }
            _ = try app.core.saveKey(vaultId: entry.vaultId, id: entry.id.isEmpty ? nil : entry.id, value: entry.value)
        } != nil
    }
}
extension URL {
    func contents() throws -> Data {
        let opened = startAccessingSecurityScopedResource()
        defer { if opened { stopAccessingSecurityScopedResource() } }
        return try Data(contentsOf: self)
    }
}

struct KeyDetails: View {
    let entry: KeyEntry
    @Environment(AppModel.self) private var app
    @State private var saves: TextFile?
    @State private var installs = false
    var body: some View {
        Panel(title: entry.value.label) {
            GroupedForm {
                Section("Public Key") {
                    Text(entry.value.publicKey).font(.callout.monospaced()).textSelection(.enabled)
                    Flow(spacing: 8) { Button("Copy") { Clipboard.text = entry.value.publicKey }; ShareLink(item: entry.value.publicKey) { Text("Share…") }; Button("Put on a Host…") { installs = true } }.buttonStyle(.bordered).padding(.vertical, 2)
                }
                Section { LabeledContent("Type", value: entry.value.algorithm); LabeledContent("Fingerprint") { Text((try? keyFingerprint(publicKey: entry.value.publicKey)) ?? "").font(.callout.monospaced()).textSelection(.enabled) } }
                if let c = entry.value.certificate, let i = try? inspectCertificate(certificate: c, publicKey: nil) {
                    Section("Certificate") {
                        LabeledContent("Name", value: i.keyId)
                        LabeledContent("For", value: i.principals.isEmpty ? "Everybody" : i.principals.joined(separator: ", "))
                        LabeledContent("Valid until", value: i.validBefore == .max ? "Forever" : Date(timeIntervalSince1970: Double(i.validBefore)).formatted())
                        LabeledContent("Signed by", value: i.caFingerprint)
                    }
                }
                if entry.value.storage == .vault, let p = entry.value.privateKey {
                    Section { Button("Export Private Key…") { Task { if await app.services.confirmIdentity(reason: "export the private key") { saves = TextFile(p) } } } } footer: { Hint("Whoever gets this file can log in with it.") }
                }
            }
        }
        .fileExporter(isPresented: Binding { saves != nil } set: { if !$0 { saves = nil } }, document: saves, contentType: .data, defaultFilename: entry.value.label) { if case .failure(let e) = $0 { app.report(e) } }
        .sheet(isPresented: $installs) { InstallKeyView(entry: entry) }
    }
}
struct TextFile: FileDocument {
    static let readableContentTypes: [UTType] = [.data, .plainText]
    let data: Data
    init(_ s: String) { data = Data(s.utf8) }
    init(data: Data) { self.data = data }
    init(configuration c: ReadConfiguration) throws { data = c.file.regularFileContents ?? Data() }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper { FileWrapper(regularFileWithContents: data) }
}

private struct InstallKeyView: View {
    let entry: KeyEntry
    @Environment(AppModel.self) private var app
    @State private var chosen = Set<String>()
    @State private var results: [String: String] = [:]
    @State private var search = ""
    var body: some View {
        Panel(title: "Put “\(entry.value.label)” on Hosts") {
            VStack(alignment: .leading, spacing: 12) {
                Text("Adds the public key to authorized_keys of the account you log in with. You need another way to log in for this once.").font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true).padding(.horizontal, 20)
                FilterField(text: $search).padding(.horizontal, 20)
                List { HostChecklist(chosen: $chosen, search: search) { results[$0] } }
            }
            .padding(.top, 8)
            .safeAreaInset(edge: .bottom) {
                WorkButton("Add to \(chosen.count) Hosts") {
                    for id in chosen {
                        results[id] = "…"
                        do { try await app.install(key: entry.id, on: id); results[id] = "Added"; chosen.remove(id) } catch { results[id] = error.userText ?? "Cancelled" }
                    }
                }
                .buttonStyle(.primary).disabled(chosen.isEmpty).padding()
            }
            .overlay { if let q = app.prompts.question(for: nil) { QuestionCard(question: q).id(q.id) } }
        }
    }
}
struct HostChecklist: View {
    @Binding var chosen: Set<String>
    let search: String
    var note: (String) -> String? = { _ in nil }
    @Environment(AppModel.self) private var app
    var body: some View {
        ForEach(app.library.hosts.filter { h in (search.isEmpty || (h.value.title + h.value.address + h.value.tags.joined(separator: " ")).localizedCaseInsensitiveContains(search)) && [nil, .ssh, .mosh].contains(h.value.settings.protocol) }) { h in
            Button { if !chosen.insert(h.id).inserted { chosen.remove(h.id) } } label: {
                HStack { Image(systemName: chosen.contains(h.id) ? "checkmark.circle.fill" : "circle").foregroundStyle(.tint); Text(h.value.title); Text(h.value.address).foregroundStyle(.secondary); Spacer(); if let n = note(h.id) { Text(n).font(.caption).foregroundStyle(.secondary).lineLimit(2) } }.contentShape(.rect)
            }
            .buttonStyle(.plain)
        }
    }
}

struct IdentityEditor: View {
    @State var entry: IdentityEntry
    @Environment(AppModel.self) private var app
    var body: some View {
        Editor(title: entry.id.isEmpty ? "New Identity" : entry.value.label, canSave: !entry.value.label.isEmpty, height: 420) {
            app.attempt { _ = try app.core.saveIdentity(vaultId: entry.vaultId, id: entry.id.isEmpty ? nil : entry.id, value: entry.value) } != nil
        } content: {
            Section {
                FormField("Name", text: $entry.value.label)
                if entry.id.isEmpty { VaultPicker(vault: $entry.vaultId) }
            }
            Section {
                FormField("User name", text: $entry.value.username).plainTyping()
                SecretField(title: "Password", text: $entry.value.password.text)
                KeyPicker(title: "Key", key: $entry.value.keyId, vault: entry.vaultId)
            }
        }
    }
}

private struct KeyDirectoryView: View {
    @Environment(AppModel.self) private var app
    @State private var name = ""
    @State private var gives = false
    var body: some View {
        Panel(title: "Public Key Page") {
            GroupedForm {
                if let d = app.account.directory {
                    if let h = d.handle {
                        Section {
                            LabeledContent("Name", value: h)
                            if let u = d.url { Text("curl \(u) >> ~/.ssh/authorized_keys").font(.callout.monospaced()).textSelection(.enabled); Button("Copy Link") { Clipboard.text = u } }
                        } footer: { Hint("Everybody who knows the name can read these public keys. That is harmless: they only open what they were added to.") }
                        Section("Published") {
                            if d.keys.isEmpty { Text("None").foregroundStyle(.secondary) }
                            ForEach(d.keys, id: \.id) { k in HStack { Text(k.label); Spacer(); WorkButton("Remove", role: .destructive) { try await app.account.unpublish(k) } } }
                        }
                        Section("Your Keys") {
                            ForEach(app.library.keys.filter { k in !d.keys.contains { $0.key == k.value.publicKey } }) { k in HStack { Text(k.value.label); Spacer(); WorkButton("Publish") { try await app.account.publish(k.value) } } }
                        }
                        Button("Give Up This Name…", role: .destructive) { gives = true }
                    } else {
                        Section { FormField("Name", text: $name).plainTyping(); WorkButton("Take This Name") { try await app.account.claim(name, ca: nil) }.disabled(name.isEmpty) } footer: { Hint("Your public keys get an address under this name, so that a colleague can add them to a server.") }
                    }
                } else { ProgressView() }
            }
        }
        .task { do { try await app.account.loadDirectory() } catch { app.report(error) } }
        .confirmationDialog("Give up the name? Its page disappears, and somebody else can take it.", isPresented: $gives, titleVisibility: .visible) { Button("Give Up", role: .destructive) { app.attempt { try await app.account.giveUpName() } } }
    }
}
