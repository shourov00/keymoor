import AppLogic
import SwiftUI
import UniformTypeIdentifiers

struct ImportView: View {
    enum Source: String, CaseIterable, Identifiable {
        case ssh = "SSH config (~/.ssh)", termius = "Termius", csv = "CSV table", putty = "PuTTY (.reg)", moba = "MobaXterm", secure = "SecureCRT (.xml)"
        var id: String { rawValue }
        /// Sandboxed editions cannot read the data of Termius.
        static var available: [Source] {
            #if os(macOS) && DIRECT
            allCases
            #else
            allCases.filter { $0 != .termius }
            #endif
        }
        var format: ImportFormat? {
            switch self {
            case .ssh, .termius: nil
            case .csv: .csv
            case .putty: .putty
            case .moba: .mobaXterm
            case .secure: .secureCrt
            }
        }
        var hint: String {
            switch self {
            case .ssh: "Choose the folder .ssh. Hosts, jump hosts, port forwardings and the keys that are named in it are taken over."
            case .csv: "Columns: Groups, Label, Tags, Hostname/IP, Protocol, Port, Username, Password. Further columns are ignored."
            case .putty: "In Windows, export HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions as a .reg file."
            case .moba: "Export the sessions in MobaXterm (.mxtsessions), or choose MobaXterm.ini."
            case .secure: "In SecureCRT: Tools, Export Settings."
            case .termius: "Reads the data of Termius on this Mac: hosts, groups, logins with their passwords, keys, snippets, port forwardings and known hosts. Termius keeps its key in your Keychain, so macOS asks for your permission. Nothing changes in Termius."
            }
        }
    }
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var source = Source.ssh
    @State private var vault = personal
    @State private var picks = false
    @State private var preview: ImportPreview?
    @State private var file: TextFile?
    @State private var name = ""

    private func readTermius() async throws {
        #if os(macOS) && DIRECT
        let (core, vault) = (app.core, vault)
        // Off the main thread, because it waits while macOS asks for permission.
        preview = try await Task.detached { try core.previewTermius(vaultId: vault, folder: Termius.folder, localKey: Termius.localKey()) }.value
        #endif
    }
    var body: some View {
        Panel(title: "Import and Export", height: 600) {
            GroupedForm {
                Section("Import") {
                    Picker("From", selection: $source) { ForEach(Source.available) { Text($0.rawValue).tag($0) } }
                    Text(source.hint).font(.callout).foregroundStyle(.secondary)
                    VaultPicker(vault: $vault)
                    if source == .termius { WorkButton("Read Termius") { try await readTermius() } } else { Button("Choose…") { picks = true } }
                }
                if let p = preview {
                    let s = p.summary()
                    Section("Found") {
                        Text([(Int(s.hosts.count), "hosts"), (Int(s.groups), "groups"), (Int(s.identities), "identities"), (Int(s.keys), "keys"), (Int(s.snippets), "snippets"), (Int(s.rules), "port forwardings"), (Int(s.knownHosts), "known hosts")].filter { $0.0 > 0 }.map { "\($0.0) \($0.1)" }.joined(separator: ", ").ifEmpty("Nothing new"))
                        if s.alreadyThere > 0 { Text("\(s.alreadyThere) are already there and stay as they are.").foregroundStyle(.secondary) }
                        DisclosureGroup("Hosts") { ForEach(s.hosts, id: \.self) { Text($0) } }
                        ForEach(s.warnings, id: \.self) { Label($0, systemImage: "exclamationmark.triangle").font(.callout) }
                        Button("Add to the Vault") {
                            app.change([.host, .group, .key, .portRule, .knownHost, .identity, .snippet, .snippetFolder]) { try app.core.finishImport(vaultId: vault, preview: p) }
                            dismiss()
                        }
                        .buttonStyle(.primary)
                    }
                }
                Section {
                    Flow(spacing: 8) {
                        Button("SSH Config File…") { name = "config"; app.attempt { file = TextFile(try app.core.exportSshConfig(vaultId: vault)) } }
                        Button("CSV Table…") { name = "hosts.csv"; app.attempt { file = TextFile(try app.core.exportCsv(vaultId: vault, passwords: false)) } }
                        Button("CSV Table with Passwords…") { Task { if await app.services.confirmIdentity(reason: "export your passwords") { name = "hosts.csv"; app.attempt { file = TextFile(try app.core.exportCsv(vaultId: vault, passwords: true)) } } } }
                    }
                    .buttonStyle(.bordered).padding(.vertical, 2)
                } header: { Text("Export") } footer: { Hint("Exported files are not encrypted. For a complete, encrypted copy use Settings, Sync and Backup.") }
            }
        }
        .onChange(of: source) { preview = nil }
        .fileImporter(isPresented: $picks, allowedContentTypes: source == .ssh ? [.folder] : [.item]) { r in
            guard case .success(let u) = r else { return }
            app.attempt {
                if let f = source.format { preview = try app.core.previewImport(vaultId: vault, format: f, file: u.contents()) } else {
                    let opened = u.startAccessingSecurityScopedResource()
                    defer { if opened { u.stopAccessingSecurityScopedResource() } }
                    preview = try app.core.previewSshFolder(vaultId: vault, folder: u.path)
                }
            }
        }
        #if os(macOS)
        .fileDialogBrowserOptions(.includeHiddenFiles)
        #endif
        .fileExporter(isPresented: Binding { file != nil } set: { if !$0 { file = nil } }, document: file, contentType: .data, defaultFilename: name) { if case .failure(let e) = $0 { app.report(e) } }
    }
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
