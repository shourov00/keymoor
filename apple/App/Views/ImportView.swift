import AppLogic
import SwiftUI
import UniformTypeIdentifiers

struct ImportView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var help = ""
    @State private var vault = personal
    @State private var picks = false
    @State private var files: [String: Data] = [:]
    @State private var password = ""
    @State private var tried = ""
    @State private var preview: ImportPreview?
    @State private var format = ExportFormat.everything
    @State private var secrets = false
    @State private var file: TextFile?
    @State private var name = ""
    private let sources = importSources()
    private let targets = exportTargets()

    /// Sandboxed editions cannot read the data of Termius.
    private static var readsTermius: Bool {
        #if os(macOS) && DIRECT
        true
        #else
        false
        #endif
    }
    private static let aboutTermius = readsTermius
        ? "Hosts, groups, logins with their passwords, keys, snippets, port forwardings and known hosts. Termius keeps its key in your Keychain, so macOS asks for your permission. Nothing changes in Termius."
        : "Only the apps for Mac, Windows and Linux can read Termius directly. Import there and turn on Sync, or export a CSV file in Termius and choose it here."

    private func readTermius() async throws {
        #if os(macOS) && DIRECT
        let (core, vault) = (app.core, vault)
        files = [:]
        // Off the main thread, because it waits while macOS asks for permission.
        preview = try await Task.detached { try core.previewTermius(vaultId: vault, folder: Termius.folder, localKey: Termius.localKey()) }.value
        #endif
    }
    private func read() async throws {
        let (core, vault, files, password) = (app.core, vault, files, password)
        preview = try await Task.detached { try core.previewImport(vaultId: vault, files: files, password: password.isEmpty ? nil : password) }.value
    }
    var body: some View {
        Panel(title: "Import and Export", height: 640) {
            GroupedForm {
                Section {
                    VaultPicker(vault: $vault)
                    Flow(spacing: 8) {
                        Button("Choose Files or a Folder…") { picks = true }.buttonStyle(.primary)
                        if Self.readsTermius { WorkButton("Read Termius") { try await readTermius() }.buttonStyle(.bordered) }
                    }
                    .padding(.vertical, 2)
                    Picker("Find the files of", selection: $help) {
                        Text("Choose an App").tag("")
                        ForEach(sources, id: \.name) { Text($0.name).tag($0.name) }
                        Text("Termius").tag("Termius")
                    }
                    if !help.isEmpty { Text(help == "Termius" ? Self.aboutTermius : sources.first { $0.name == help }?.hint ?? "").font(.callout).foregroundStyle(.secondary) }
                } header: { Text("Import") } footer: { Hint("Files that another app saved or exported, also several at once or a ZIP archive. What they are is found out by itself.") }
                if let p = preview { found(p, p.summary()) }
                Section {
                    Picker("For", selection: $format) { ForEach(targets, id: \.format) { Text($0.name).tag($0.format) } }
                    if let t = targets.first(where: { $0.format == format }) { Text(t.hint).font(.callout).foregroundStyle(.secondary) }
                    if format != .knownHosts { Toggle("With passwords and private keys", isOn: $secrets) }
                    Button("Save File…") { Task { await export() } }.buttonStyle(.bordered)
                } header: { Text("Export") } footer: { Hint(secrets ? "The file is not encrypted. Everybody who gets it can use your servers. Delete it as soon as you are done. For a safe copy use Settings, Sync and Backup." : "For a complete, encrypted copy use Settings, Sync and Backup.") }
            }
        }
        .onChange(of: vault) { preview = nil }
        .fileImporter(isPresented: $picks, allowedContentTypes: [.item, .folder], allowsMultipleSelection: true) { r in
            guard case .success(let all) = r else { return }
            Task {
                do {
                    files = try await Task.detached { try chosen(all) }.value
                    (password, tried) = ("", "")
                    try await read()
                } catch { app.report(error) }
            }
        }
        #if os(macOS)
        .fileDialogBrowserOptions(.includeHiddenFiles)
        #endif
        .fileExporter(isPresented: Binding { file != nil } set: { if !$0 { file = nil } }, document: file, contentType: .data, defaultFilename: name) { if case .failure(let e) = $0 { app.report(e) } }
    }
    private func export() async {
        let withSecrets = secrets && format != .knownHosts
        if withSecrets, await !app.services.confirmIdentity(reason: "export your passwords and keys") { return }
        app.attempt {
            let f = try app.core.exportFiles(vaultId: vault, format: format, secrets: withSecrets)
            name = f.name
            file = TextFile(data: f.data)
        }
    }
    private func found(_ p: ImportPreview, _ s: ImportSummary) -> some View {
        Section("Found in " + s.apps.joined(separator: ", ")) {
            Text([(Int(s.hosts.count), "host"), (Int(s.groups), "group"), (Int(s.identities), "identity"), (Int(s.keys), "key"), (Int(s.snippets), "snippet"), (Int(s.rules), "port forwarding"), (Int(s.knownHosts), "known host")].filter { $0.0 > 0 }.map { Words.count($0.0, $0.1, $0.1 == "identity" ? "identities" : nil) }.joined(separator: ", ").ifEmpty("Nothing new"))
            if s.alreadyThere > 0 { Text(s.alreadyThere == 1 ? "1 is already there and stays as it is." : "\(s.alreadyThere) are already there and stay as they are.").foregroundStyle(.secondary) }
            if s.locked && !files.isEmpty {
                SecretField(title: "Password of the other app", text: $password)
                WorkButton("Read Again") { try await read(); tried = password }.disabled(password.isEmpty)
                Text(!tried.isEmpty && tried == password ? "This password does not open them. Try another one, or import without them." : "Its saved passwords are protected. Enter the master password you chose there, or import without them.").font(.callout).foregroundStyle(.secondary)
            }
            DisclosureGroup("Hosts") { ForEach(Array(s.hosts.enumerated()), id: \.offset) { Text($1) } }
            ForEach(s.warnings, id: \.self) { Label($0, systemImage: "exclamationmark.triangle").font(.callout) }
            Button("Add to the Vault") {
                app.change([.host, .group, .key, .portRule, .knownHost, .identity, .snippet, .snippetFolder]) { try app.core.finishImport(vaultId: vault, preview: p) }
                dismiss()
            }
            .buttonStyle(.primary)
        }
    }
}

/// The contents of chosen files, and of all files in chosen folders, by their path from there.
private func chosen(_ all: [URL]) throws -> [String: Data] {
    var (out, left) = ([String: Data](), 128 << 20)
    func add(_ u: URL, _ name: String) throws {
        let v = try u.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey])
        // Larger files only lie in the same folder.
        guard v.isRegularFile == true, let size = v.fileSize, size <= 16 << 20, size <= left else { return }
        left -= size
        out[name] = try? Data(contentsOf: u)
    }
    for u in all {
        let opened = u.startAccessingSecurityScopedResource()
        defer { if opened { u.stopAccessingSecurityScopedResource() } }
        guard try u.resourceValues(forKeys: [.isDirectoryKey]).isDirectory == true else { try add(u, u.lastPathComponent); continue }
        let root = u.resolvingSymlinksInPath().path
        for case let f as URL in FileManager.default.enumerator(at: u, includingPropertiesForKeys: [.isRegularFileKey, .fileSizeKey]) ?? .init() {
            let path = f.resolvingSymlinksInPath().path
            try add(f, u.lastPathComponent + (path.hasPrefix(root) ? String(path.dropFirst(root.count)) : "/" + f.lastPathComponent))
        }
    }
    return out
}
extension String { func ifEmpty(_ s: String) -> String { isEmpty ? s : self } }

struct CloudAccountsView: View {
    @Environment(AppModel.self) private var app
    @State private var edited: CloudAccountEntry?
    @State private var gone: [HostEntry] = []
    @State private var deleting: CloudAccountEntry?
    var body: some View {
        Panel(title: "Cloud Accounts") {
            if app.library.clouds.isEmpty {
                Nothing(title: "No Cloud Accounts", symbol: "cloud", text: "Machines at AWS, DigitalOcean and Azure appear here as hosts. " + Self.promise, button: "Add Account…", action: add)
            } else {
                GroupedForm {
                    Section {
                        ForEach(app.library.clouds) { row($0) }
                        Button("Add Account…", systemImage: "plus", action: add).buttonStyle(.bordered)
                    } footer: { Hint(Self.promise) }
                }
            }
        }
        .sheet(item: $edited) { CloudEditor(entry: $0) }
        .confirmationDialog("\(gone.count) hosts no longer exist at the provider. Delete them here too?", isPresented: Binding { !gone.isEmpty } set: { if !$0 { gone = [] } }, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { [gone] in app.change([.host]) { for h in gone { try app.core.delete(vaultId: h.vaultId, id: h.id, withContents: false) } } }
            Button("Keep", role: .cancel) {}
        }
        .confirmationDialog("Remove “\(deleting?.value.label ?? "")”?", isPresented: Binding { deleting != nil } set: { if !$0 { deleting = nil } }, titleVisibility: .visible) {
            Button("Remove", role: .destructive) { if let c = deleting { app.change([.cloudAccount]) { try app.core.delete(vaultId: c.vaultId, id: c.id, withContents: false) } } }
        } message: { Text("The hosts that came from it stay.") }
    }
    private static let promise = "Read access to the list of machines is enough. The key is kept encrypted in your vault and only sent to the provider."
    private func add() { edited = .init(vaultId: personal, id: "", value: blankCloudAccount()) }
    private func row(_ c: CloudAccountEntry) -> some View {
        HStack(spacing: 12) {
            KindMark(symbol: "cloud.fill", tone: .info, size: 32)
            VStack(alignment: .leading, spacing: 2) {
                Text(c.value.label).fontWeight(.medium).lineLimit(1)
                Text(name(c.value.provider) + (c.value.region.isEmpty ? "" : " · " + c.value.region)).font(.caption).foregroundStyle(Look.textFaint).lineLimit(1)
            }
            Spacer(minLength: 0)
            WorkButton("Fetch Hosts") {
                let r = try await app.core.refreshCloudAccount(accountId: c.id)
                app.library.refresh([.host, .group, .cloudAccount])
                app.report("\(c.value.label): \(r.added) new, \(r.updated) updated")
                gone = r.gone
            }
            .buttonStyle(.bordered)
            Menu {
                Button("Edit…", systemImage: "pencil") { edited = c }
                Button("Remove…", systemImage: "trash", role: .destructive) { deleting = c }
            } label: { Dots() }
            .iconMenu().accessibilityLabel("More for \(c.value.label)")
        }
    }
    private func name(_ p: CloudProvider) -> String { p == .aws ? "AWS" : p == .azure ? "Azure" : "DigitalOcean" }
}
private struct CloudEditor: View {
    @State var entry: CloudAccountEntry
    @Environment(AppModel.self) private var app
    var body: some View {
        Editor(title: entry.id.isEmpty ? "New Cloud Account" : entry.value.label, canSave: !entry.value.label.isEmpty && entry.value.secret?.isEmpty == false, action: {
            app.attempt { _ = try app.core.saveCloudAccount(vaultId: entry.vaultId, id: entry.id.isEmpty ? nil : entry.id, value: entry.value) } != nil
        }) {
            Section {
                FormField("Name", text: $entry.value.label)
                Picker("Provider", selection: $entry.value.provider) { Text("AWS (EC2)").tag(CloudProvider.aws); Text("DigitalOcean").tag(CloudProvider.digitalOcean); Text("Azure").tag(CloudProvider.azure) }
            }
            Section {
                switch entry.value.provider {
                case .aws:
                    FormField("Region", text: $entry.value.region, prompt: Text("eu-central-1")).plainTyping()
                    FormField("Access key ID", text: $entry.value.clientId).plainTyping()
                    SecretField(title: "Secret access key", text: $entry.value.secret.text)
                case .digitalOcean: SecretField(title: "Access token", text: $entry.value.secret.text)
                case .azure:
                    FormField("Tenant ID", text: $entry.value.tenantId).plainTyping()
                    FormField("Subscription ID", text: $entry.value.subscriptionId).plainTyping()
                    FormField("Client ID", text: $entry.value.clientId).plainTyping()
                    SecretField(title: "Client secret", text: $entry.value.secret.text)
                }
            }
            Section {
                Toggle("Use private addresses", isOn: $entry.value.usePrivateIp)
                Picker("Put hosts into", selection: $entry.value.groupId) { Text("A new group").tag(String?.none); ForEach(app.library.groups.filter { $0.vaultId == entry.vaultId }) { Text($0.value.label).tag(String?.some($0.id)) } }
            }
        }
    }
}
