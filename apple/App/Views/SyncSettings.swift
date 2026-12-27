import AppLogic
import SwiftUI

struct SyncSettings: View {
    @Environment(AppModel.self) private var app
    @State private var busy = false
    @State private var export = false
    @State private var restore = false
    @State private var erases = false
    var body: some View {
        let v = app.library.vault(personal)
        Section {
            if app.sync.route != .firebase { GoogleOffer() }
            if app.sync.route != .off || Launcher.shared.iCloud != nil || app.account.isConfigured {
                Picker("Sync with", selection: Binding { app.sync.route } set: { choose($0) }) {
                    Text("Nothing, keep it on this device").tag(SyncCenter.Route.off)
                    if Launcher.shared.iCloud != nil || app.sync.route == .iCloud { Text("iCloud").tag(SyncCenter.Route.iCloud) }
                    // Getting there takes the button: a sheet does not open while a menu closes.
                    if app.sync.route == .firebase { Text("Google account").tag(SyncCenter.Route.firebase) }
                    if app.account.isConfigured { Text("My \(Product.name) account").tag(SyncCenter.Route.server) }
                }
                .disabled(busy)
            }
            if app.sync.route != .off {
                LabeledContent("Status") { HStack { if app.sync.phase == .syncing || app.sync.phase == .starting { ProgressView().controlSize(.small) }; Text(status).multilineTextAlignment(.trailing) } }
                Button("Sync Now") { app.sync.syncNow() }
            }
            if app.sync.route == .firebase, app.sync.mustSignInToGoogle { GoogleButton(title: "Sign in with Google again") { try await SignIn.shared.firebase(app.sync) }.frame(maxWidth: .infinity).padding(.vertical, 6) }
        } footer: { if app.sync.route != .off { Text("Everything is encrypted on this device first. If you lose all devices and the recovery key, nobody can get your data back, so keep the recovery key safe.") } }
        if let f = app.sync.firebase, !f.uid.isEmpty { FirebaseSection(status: f) }
        if let v, app.sync.route != .off {
            if v.state == .locked { UnlockSection(vault: v) } else {
                Section {
                    Toggle("Passwords and private keys too", isOn: Binding { v.syncCredentials } set: { set(v, credentials: $0, logs: v.syncLogs) })
                    if !app.sync.isShared || v.syncLogs { Toggle("Session logs too", isOn: Binding { v.syncLogs } set: { set(v, credentials: v.syncCredentials, logs: $0) }) }
                }
                AccessSection(vault: v)
            }
        }
        Section {
            Button("Save Encrypted Backup…") { export = true }.sheet(isPresented: $export) { BackupView() }
            Button("Restore from Backup…") { restore = true }.sheet(isPresented: $restore) { RestoreView() }
        } header: { Text("Backup") } footer: { Text("One file with everything, locked with a passphrase. Keys in a Secure Enclave cannot be part of it.") }
        if app.sync.route == .off, Launcher.shared.iCloud != nil {
            Button("Delete My Data from iCloud…", role: .destructive) { erases = true }
            .confirmationDialog("Delete everything from iCloud?", isPresented: $erases, titleVisibility: .visible) {
                Button("Delete from iCloud", role: .destructive) { app.attempt { try await Launcher.shared.iCloud?.deleteEverything(); app.report("Deleted from iCloud.") } }
            } message: { Text("Syncing stops on your other devices as well. What is stored on each device stays there.") }
        }
    }
    private var status: String {
        switch app.sync.phase {
        case .off: "Off"
        case .starting: "Starting"
        case .syncing: "Syncing"
        case .upToDate: "Up to date" + (app.sync.lastSync.map { ", " + $0.formatted(date: .omitted, time: .shortened) } ?? "")
        case .offline: "Offline"
        case .locked: "Locked"
        case .failed(let e): e
        }
    }
    private func choose(_ r: SyncCenter.Route) {
        busy = true
        Task {
            do { try await app.sync.use(r) } catch { app.report(error) }
            busy = false
        }
    }
    private func set(_ v: Vault, credentials: Bool, logs: Bool) { app.change([]) { try app.core.updateVault(id: v.id, name: v.name, syncCredentials: credentials, syncLogs: logs) } }
}

struct UnlockSection: View {
    let vault: Vault
    @Environment(AppModel.self) private var app
    @State private var recovery = ""
    @State private var passphrase = ""
    @State private var request: (request: Data, code: String)?
    var body: some View {
        Section {
            Text("The vault is already in use on another device, and this one needs its key.")
            if vault.kind == .personal, app.sync.route != .firebase { Text("With iCloud Keychain switched on, the key arrives by itself within a few minutes.").foregroundStyle(.secondary) }
            HStack { FormField("Recovery key", text: $recovery).plainTyping().font(.body.monospaced()); Button("Open") { app.attempt { try app.sync.unlock(vault.id, recoveryKey: recovery) } }.disabled(recovery.isEmpty) }
            HStack { SecretField(title: "Passphrase", text: $passphrase, prompt: "If you set one").onSubmit(open); Button("Open", action: open).disabled(passphrase.isEmpty) }
        } header: { Text("Locked") }
        if vault.kind == .personal, app.sync.route == .firebase {
            Section("Let Another Device Open It") {
                if let code = app.sync.joinCode {
                    LabeledContent("Code") { Text(code).font(.title3.monospaced()).textSelection(.enabled) }
                    Text("On a device that is already in, open \(Product.name). It says that this device wants to join. Type the code there.").font(.callout)
                } else { WorkButton("Ask My Other Devices") { _ = try await app.sync.askOtherDevices() } }
            }
        } else if vault.kind == .personal {
            Section("Let Another Device Open It") {
                if let r = request {
                    LabeledContent("Code") { Text(r.code).font(.title3.monospaced()).textSelection(.enabled) }
                    Text("Send the request to a device that is already in (Settings, Sync and Backup, Let a Device In). Type the code there yourself; do not send it along.").font(.callout)
                    HStack { Button("Copy Request") { Clipboard.text = r.request.base64URL }; ShareLink("Send Request", item: r.request.base64URL) }
                } else { Button("Make a Request") { request = app.attempt { try app.sync.requestAccess(vault.id) } } }
            }
        }
    }
    private func open() { app.attempt { try app.sync.unlock(vault.id, passphrase: passphrase) } }
}

struct AccessSection: View {
    let vault: Vault
    @Environment(AppModel.self) private var app
    @State private var holders: [KeyHolder] = []
    @State private var revoked: KeyHolder?
    @State private var lets = false
    @State private var asksPassphrase = false
    @State private var passphrase = ""
    @State private var again = ""
    var body: some View {
        Section("Who Can Open It") {
            ForEach(holders, id: \.id) { h in
                HStack {
                    Image(systemName: symbol(h.kind)).frame(width: 24).foregroundStyle(.tint)
                    Text(name(h) + (h.isThisDevice ? " (this device)" : ""))
                    Spacer()
                    if !h.isThisDevice, h.kind == .device || h.kind == .member || h.kind == .passphrase { Button("Shut Out…", role: .destructive) { revoked = h }.buttonStyle(.borderless) }
                }
            }
            Button("New Recovery Key…") { Task { if await app.services.confirmIdentity(reason: "make a new recovery key") { app.attempt { app.sync.newRecoveryKey = try app.sync.makeRecoveryKey(vault.id) } } } }
            Button("Set a Passphrase…") { (passphrase, again) = ("", ""); asksPassphrase = true }
            if vault.kind == .personal, app.sync.route != .firebase { Button("Let a Device In…") { lets = true } }
        }
        .task(id: app.sync.lastSync) { holders = (try? app.core.keyHolders(vaultId: vault.id)) ?? [] }
        .sheet(isPresented: $lets) { LetInView(vault: vault) }
        .alert("Passphrase", isPresented: $asksPassphrase) {
            SecureField("At least 12 characters", text: $passphrase)
            SecureField("Again", text: $again)
            Button("Cancel", role: .cancel) {}
            Button("Save") {
                guard passphrase == again, passphrase.count >= 12 else { return app.report("The two differ or are too short.") }
                let (core, p) = (app.core, passphrase)
                // Stretching the passphrase takes a moment on purpose.
                app.attempt { try await Task.detached { try core.setVaultPassphrase(vaultId: vault.id, passphrase: p) }.value; app.sync.syncNow() }
            }
        } message: { Text("Opens the vault on a new device, instead of the recovery key.") }
        .confirmationDialog("Shut out “\(revoked.map(name) ?? "")”?", isPresented: Binding { revoked != nil } set: { if !$0 { revoked = nil } }, titleVisibility: .visible) {
            Button("Shut Out", role: .destructive) { if let r = revoked { app.attempt { try app.sync.revoke(r, in: vault.id) } } }
        } message: { Text("It gets nothing new from now on. What it already has, it may keep: change the passwords and keys that were on a lost device.") }
    }
    private func name(_ h: KeyHolder) -> String {
        switch h.kind {
        case .keychain: "iCloud Keychain"
        case .recoveryKey: "Recovery key"
        case .passphrase: "Passphrase"
        default: h.label
        }
    }
    private func symbol(_ k: KeyHolderKind) -> String {
        switch k {
        case .keychain: "key.icloud"
        case .recoveryKey: "lifepreserver"
        case .passphrase: "textformat.abc"
        case .device: "laptopcomputer.and.iphone"
        case .member: "person"
        }
    }
}
private struct LetInView: View {
    let vault: Vault
    @Environment(AppModel.self) private var app
    @State private var text = ""
    @State private var code = ""
    private var request: Data? {
        var t = text.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while t.count % 4 != 0 { t += "=" }
        return t.isEmpty ? nil : Data(base64Encoded: t)
    }
    var body: some View {
        let who = request.flatMap { try? describeAccessRequest(request: $0) }
        Editor(title: "Let a Device In", save: "Let In", canSave: who != nil && !code.isEmpty, height: 420, action: {
            guard let request else { return false }
            return app.attempt { try app.sync.approve(request, code: code, in: vault.id) } != nil
        }) {
            Section { FormField("Request", text: $text, axis: .vertical).lineLimit(3...6).font(.callout.monospaced()).plainTyping(); if let who { LabeledContent("From", value: who) } } footer: { Text("Make the request on the new device and send it here.") }
            Section { FormField("Code shown on the new device", text: $code).plainTyping().font(.title3.monospaced()) } footer: { Text("Read it from the screen of the new device. If somebody else sent you the request, they would get everything in this vault.") }
        }
    }
}

struct RecoveryKeyView: View {
    let key: String
    @Environment(AppModel.self) private var app
    @State private var saved = false
    @State private var file: TextFile?
    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Label("Your Recovery Key", systemImage: "lifepreserver").font(.title2.bold())
            Text("If you lose your devices, this is the only way to your data. Write it down or save it in a password manager. It is not shown again, but you can make a new one under Settings, Sync and Backup.")
            Text(key).font(.title3.monospaced()).textSelection(.enabled).padding().frame(maxWidth: .infinity).background(.quaternary, in: .rect(cornerRadius: 10))
            HStack { Button("Copy") { Clipboard.copySecret(key) }; Button("Save as File…") { file = TextFile("\(Product.name) recovery key\n\n\(key)\n") } }
            Toggle("I have kept it in a safe place", isOn: $saved)
            HStack {
                Button("Later") { app.sync.newRecoveryKey = nil }
                Spacer()
                Button("Done") { app.sync.newRecoveryKey = nil }.buttonStyle(.primary).disabled(!saved)
            }
        }
        .padding(28).frame(maxWidth: 520)
        .interactiveDismissDisabled()
        .fileExporter(isPresented: Binding { file != nil } set: { if !$0 { file = nil } }, document: file, contentType: .plainText, defaultFilename: "Recovery key.txt") { _ in }
    }
}

private struct BackupView: View {
    @Environment(AppModel.self) private var app
    @State private var passphrase = ""
    @State private var again = ""
    @State private var logs = false
    @State private var busy = false
    @State private var file: TextFile?
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        Editor(title: "Save Backup", save: busy ? "Working…" : "Save…", canSave: !busy && passphrase.count >= 12 && passphrase == again, height: 380, action: make) {
            Section { SecretField(title: "Passphrase", text: $passphrase, prompt: "At least 12 characters"); SecretField(title: "Again", text: $again) } footer: { Text("Without the passphrase, the backup cannot be opened by anybody.") }
            Toggle("Session logs too", isOn: $logs)
        }
        .fileExporter(isPresented: Binding { file != nil } set: { if !$0 { file = nil } }, document: file, contentType: .data, defaultFilename: "\(Product.name) \(Date().formatted(.iso8601.year().month().day())).backup") { r in
            if case .failure(let e) = r { app.report(e) } else { dismiss() }
        }
    }
    private func make() -> Bool {
        busy = true
        let (core, p, l, ids) = (app.core, passphrase, logs, app.library.vaults.filter { $0.state != .locked }.map(\.id))
        Task {
            do { file = TextFile(data: try await Task.detached { try core.exportBackup(vaultIds: ids, passphrase: p, includeLogs: l) }.value) } catch { app.report(error) }
            busy = false
        }
        return false
    }
}
private struct RestoreView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var picks = false
    @State private var data: Data?
    @State private var name = ""
    @State private var passphrase = ""
    @State private var vault = personal
    @State private var busy = false
    var body: some View {
        Editor(title: "Restore", save: busy ? "Working…" : "Restore", canSave: !busy && data != nil && !passphrase.isEmpty, height: 380, action: go) {
            Section { Button(name.isEmpty ? "Choose Backup…" : name) { picks = true }; SecretField(title: "Passphrase", text: $passphrase); VaultPicker(vault: $vault) } footer: { Text("Adds what is missing here and takes over what is newer in the backup. Nothing is deleted.") }
        }
        .fileImporter(isPresented: $picks, allowedContentTypes: [.item]) { if case .success(let u) = $0 { app.attempt { data = try u.contents(); name = u.lastPathComponent } } }
    }
    private func go() -> Bool {
        guard let data else { return false }
        busy = true
        let (core, p, v) = (app.core, passphrase, vault)
        Task {
            do {
                let n = try await Task.detached { try core.restoreBackup(vaultId: v, file: data, passphrase: p) }.value
                app.library.refresh([.host, .group, .key, .identity, .snippet, .snippetFolder, .portRule, .knownHost, .workspace, .theme, .sessionLog, .cloudAccount])
                app.report("\(n) items restored")
                dismiss()
            } catch { app.report(error) }
            busy = false
        }
        return false
    }
}

struct SignInButtons: View {
    @Environment(AppModel.self) private var app
    var body: some View {
        if SignIn.hasApple { WorkButton(work: { try await SignIn.shared.apple(app.account) }) { Label("Sign in with Apple", systemImage: "apple.logo").frame(maxWidth: 260) }.buttonStyle(.primary).tint(.black).environment(\.onAccent, .white) }
        if SignIn.hasGoogle { WorkButton(work: { try await SignIn.shared.google(app.account) }) { Text("Sign in with Google").frame(maxWidth: 260) }.buttonStyle(.bordered) }
    }
}
struct AccountSettings: View {
    @Environment(AppModel.self) private var app
    @State private var deletes = false
    var body: some View {
        @Bindable var app = app
        if !app.account.signedIn {
            Section {
                if app.account.mustSignInAgain { Label("You were signed out. Sign in again.", systemImage: "exclamationmark.triangle") }
                SignInButtons()
            } footer: { Text("Optional. An account is only needed to sync without iCloud, for shared vaults, for shared terminals and for the public key page. The server stores encrypted data it cannot read.") }
        } else {
            Section("Ways to Sign In") {
                let have = app.account.info?.providers ?? []
                ForEach(have, id: \.self) { p in HStack { Text(p.capitalized); Spacer(); if have.count > 1 { WorkButton("Remove", role: .destructive) { try await app.account.remove(p == "apple" ? .apple : .google) } } } }
                if !have.isEmpty, !have.contains("apple"), SignIn.hasApple { WorkButton("Add Apple") { try await SignIn.shared.apple(app.account) } }
                if !have.isEmpty, !have.contains("google"), SignIn.hasGoogle { WorkButton("Add Google") { try await SignIn.shared.google(app.account) } }
            }
            if let i = app.account.info {
                Section("Signed In On") {
                    ForEach(i.sessions, id: \.id) { s in HStack { VStack(alignment: .leading) { Text(s.device + (s.current ? " (this device)" : "")); Text("Last used " + s.used.date.formatted(.relative(presentation: .named))).font(.caption).foregroundStyle(.secondary) }; Spacer(); if !s.current { WorkButton("Sign Out", role: .destructive) { try await app.account.end(s) } } } }
                }
                Section { LabeledContent("Storage", value: "\(i.bytes.bytes) of \(i.quota.bytes)") }
            }
            Section { WorkButton("Sign Out") { try await app.account.signOut() }; Button("Delete Account…", role: .destructive) { deletes = true } }
                .confirmationDialog("Delete the account?", isPresented: $deletes, titleVisibility: .visible) {
                    Button("Delete Account", role: .destructive) { app.attempt { if try await !app.account.delete() { app.report("Deleted. Apple could not be told: remove the app in the system settings under your Apple Account, Sign in with Apple.") } } }
                } message: { Text("Everything on the server is deleted at once, also vaults you shared with others. What is on this device stays.") }
        }
        Section { TextField("Name others see", text: Binding { app.guestName } set: { app.guestName = $0 }) } footer: { Text("In shared terminals and shared vaults.") }
    }
}

struct VaultSettings: View {
    @Environment(AppModel.self) private var app
    @State private var name = ""
    @State private var opened: Vault?
    @State private var invitation = ""
    @State private var joins = false
    var body: some View {
        let shared = app.library.vaults.filter { $0.kind == .shared }
        if !app.account.signedIn { Section { SignInButtons() } footer: { Text("Shared vaults need an account.") } } else {
            Section("Vaults") {
                if shared.isEmpty { Text("None yet").foregroundStyle(.secondary) }
                ForEach(shared) { v in
                    Button { opened = v } label: { HStack { Image(systemName: "person.2"); Text(v.name); Spacer(); Text(v.state == .locked ? "Waiting for the owner" : v.role == .owner ? "Owner" : v.role == .editor ? "Can edit" : "Can view").foregroundStyle(.secondary); Image(systemName: "chevron.right").foregroundStyle(.tertiary) }.contentShape(.rect) }.buttonStyle(.plain)
                }
            }
            Section("New Shared Vault") { HStack { TextField("Name", text: $name); WorkButton("Create") { try await app.account.createVault(name, myName: app.guestName); name = "" }.disabled(name.isEmpty) } }
            Section("Join") { HStack { TextField("Invitation link", text: $invitation).plainTyping(); Button("Join…") { joins = true }.disabled(!invitation.contains("/i/")) } }
                .sheet(item: $opened) { VaultView(vault: $0) }
                .sheet(isPresented: $joins) { JoinVaultView(link: invitation) }
        }
    }
}
private struct VaultView: View {
    let vault: Vault
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var members: [VaultMember] = []
    @State private var waiting: [WaitingMember] = []
    @State private var link: String?
    @State private var approving: WaitingMember?
    @State private var code = ""
    @State private var leaves = false
    var body: some View {
        Panel(title: vault.name, height: 640) {
            Form {
                if vault.state == .locked { Section { Text("The owner has to let you in: tell them the code you were shown when joining. If you have the recovery key of the vault, you can use that too.") }; UnlockSection(vault: vault) }
                if !waiting.isEmpty {
                    Section("Want to Join") { ForEach(waiting, id: \.requestId) { w in HStack { VStack(alignment: .leading) { Text(w.name); Text(w.device).font(.caption).foregroundStyle(.secondary) }; Spacer(); Button("Let In…") { code = ""; approving = w } } } }
                }
                Section("Members") {
                    ForEach(members, id: \.id) { m in
                        HStack {
                            Text(m.label + (m.me ? " (you)" : ""))
                            Spacer()
                            if vault.role == .owner, !m.me, m.role != "owner" {
                                Menu(m.role == "viewer" ? "Can view" : "Can edit") {
                                    Button("Can edit") { act { try await app.core.setMemberRole(vaultId: vault.id, memberId: m.id, canEdit: true) } }
                                    Button("Can view") { act { try await app.core.setMemberRole(vaultId: vault.id, memberId: m.id, canEdit: false) } }
                                    Button("Remove", role: .destructive) { act { try await app.core.removeMember(vaultId: vault.id, memberId: m.id) } }
                                }.fixedSize()
                            } else { Text(m.role.capitalized).foregroundStyle(.secondary) }
                        }
                    }
                }
                if vault.role == .owner {
                    Section {
                        if let link { Text(link).font(.caption.monospaced()).textSelection(.enabled); HStack { Button("Copy") { Clipboard.text = link }; if let u = URL(string: link) { ShareLink(item: u) } } }
                        WorkButton("Invite Somebody Who Can Edit") { link = try await app.core.inviteToVault(vaultId: vault.id, canEdit: true) }
                        WorkButton("Invite Somebody Who Can View") { link = try await app.core.inviteToVault(vaultId: vault.id, canEdit: false) }
                    } header: { Text("Invite") } footer: { Text("After they joined, they tell you a code. Only when you typed it in can they read the vault.") }
                    if vault.state == .active { AccessSection(vault: vault) }
                }
                Button(vault.role == .owner ? "Delete Vault…" : "Leave Vault…", role: .destructive) { leaves = true }
            }
            .formStyle(.grouped)
        }
        .task { while !Task.isCancelled { await load(); try? await Task.sleep(for: .seconds(6)) } }
        .alert("Code of \(approving?.name ?? "")", isPresented: Binding { approving != nil } set: { if !$0 { approving = nil } }) {
            TextField("Code", text: $code).plainTyping()
            Button("Cancel", role: .cancel) {}
            Button("Let In") { [approving] in if let w = approving { act { try await app.core.approveMember(vaultId: vault.id, member: w, code: code) } } }
        } message: { Text("Ask them for it in a call or in person, not over the channel you sent the invitation through.") }
        .confirmationDialog(vault.role == .owner ? "Delete the vault for everybody?" : "Leave the vault?", isPresented: $leaves, titleVisibility: .visible) {
            Button(vault.role == .owner ? "Delete Vault" : "Leave", role: .destructive) { app.attempt { try await app.account.leave(vault.id); dismiss() } }
        } message: { Text("Its hosts, keys and snippets disappear from this device.") }
    }
    private func load() async {
        members = (try? await app.core.vaultMembers(vaultId: vault.id)) ?? members
        if vault.role == .owner { waiting = (try? await app.core.waitingMembers(vaultId: vault.id)) ?? waiting }
    }
    private func act(_ f: @escaping () async throws -> Void) { app.attempt { try await f(); await load(); app.sync.syncNow() } }
}
struct JoinVaultView: View {
    let link: String
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    var body: some View {
        Panel(title: "Join a Shared Vault", height: 380) {
            Form {
                if !app.account.signedIn { Section { SignInButtons() } footer: { Text("Sign in to join.") } } else {
                    Section { TextField("Your name", text: $name); WorkButton("Join") { try await app.account.join(link, myName: name); dismiss() }.buttonStyle(.primary).disabled(name.isEmpty) } footer: { Text("The owner sees this name. You then get a code to tell them.") }
                }
            }
            .formStyle(.grouped)
        }
        .onAppear { name = app.guestName }
    }
}
