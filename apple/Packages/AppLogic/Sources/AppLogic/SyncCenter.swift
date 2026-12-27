import Foundation
import Observation
#if canImport(UIKit)
import UIKit
#endif

@MainActor
public protocol CloudSync: AnyObject {
    /// There is an iCloud account on this device and the app may use it.
    func isAvailable() async -> Bool
    /// Keeps the vault in step from now on. Reports each finished round, first after everything new
    /// was fetched.
    func start(vault: String, core: Core, report: @escaping @MainActor (Result<Void, Error>) -> Void)
    func stop()
    func push()
    func syncNow()
}

@MainActor @Observable
public final class SyncCenter {
    public enum Route: String, Codable, CaseIterable, Sendable { case off, iCloud, server, firebase }
    public enum Phase: Equatable { case off, starting, upToDate, syncing, offline, locked, failed(String) }

    public private(set) var route = Route.off
    /// By vault.
    public private(set) var phases: [String: Phase] = [:]
    public private(set) var lastSync: Date?
    public private(set) var firebase: FirebaseStatus?
    /// Google wants the user to sign in again.
    public private(set) var mustSignInToGoogle = false
    /// New devices that ask to be let in. Only with Firebase; elsewhere the request is sent by hand.
    public private(set) var waiting: [WaitingDevice] = []
    /// Every sign-in to the Google account: this one, the other open ones, then those that ended.
    public private(set) var sessions: [FirebaseSession] = []
    /// To be typed on a device that is already in.
    public private(set) var joinCode: String?
    /// Shown once, to be written down.
    public var newRecoveryKey: String?
    /// The Firebase project that everybody with this build syncs through, if there is one.
    @ObservationIgnored public var sharedProject: String?
    public var isShared: Bool { sharedProject != nil && firebase?.project.projectId == sharedProject }
    @ObservationIgnored unowned let app: AppModel
    @ObservationIgnored let cloud: CloudSync?
    @ObservationIgnored private var loops: [String: (task: Task<Void, Never>, wake: Wake)] = [:]
    @ObservationIgnored private var running = false

    init(app: AppModel, cloud: CloudSync?) {
        (self.app, self.cloud) = (app, cloud)
        route = (try? app.core.localPreference(name: "sync")).flatMap(Route.init) ?? .off
        firebase = try? app.core.firebaseStatus()
        app.core.describeDevice(about: DeviceInfo(label: app.services.deviceName, system: Self.system, app: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""))
    }
    private static var system: String {
        let v = ProcessInfo.processInfo.operatingSystemVersion
        #if os(macOS)
        let name = "macOS"
        #else
        let name = UIDevice.current.userInterfaceIdiom == .pad ? "iPadOS" : "iOS"
        #endif
        return "\(name) \(v.majorVersion).\(v.minorVersion)"
    }
    public var phase: Phase { phases[personal] ?? (route == .off ? .off : .starting) }

    public func use(_ r: Route) async throws {
        guard r != route else { return }
        if r == .iCloud, await cloud?.isAvailable() != true { throw SyncProblem.noICloud }
        if r == .server, !app.core.isSignedIn() { throw SyncProblem.notSignedIn }
        if r == .firebase { return try await useFirebase() }
        stopPersonal()
        let state = app.library.vault(personal)?.state ?? .off
        if r != .off {
            if state == .off {
                let s = try app.core.enableSync(vaultId: personal, deviceLabel: app.services.deviceName)
                // Kept back until it is certain that no other device was first.
                app.services.writeSecret("new-vault-key", s.keychainSecret, shared: false)
                app.services.writeSecret("new-recovery-key", Data(s.recoveryKey.utf8), shared: false)
            } else if try r == .server || app.core.localPreference(name: Self.lastRoute) != r.rawValue {
                // What was sent somewhere else is not known here.
                try app.core.resetSync(vaultId: personal)
            }
            if r == .server { try await app.core.syncPersonalVaultOnServer() }
        }
        route = r
        try app.core.setLocalPreference(name: "sync", value: r.rawValue)
        if r != .off { try app.core.setLocalPreference(name: Self.lastRoute, value: r.rawValue) }
        app.library.refresh([])
        startPersonal()
    }
    private static let lastRoute = "sync-last"

    func start() {
        guard !running else { return }
        running = true
        startPersonal()
        startShared()
    }
    func pause() {
        running = false
        loops.values.forEach { $0.task.cancel() }
        loops = [:]
        cloud?.stop()
    }
    private func stopPersonal() {
        loops.removeValue(forKey: personal)?.task.cancel()
        cloud?.stop()
        phases[personal] = nil
        (waiting, sessions) = ([], [])
        joinCode = nil
    }
    private func startPersonal() {
        guard running else { return }
        switch route {
        case .off: break
        case .server: if app.core.isSignedIn() { loop(personal) } else { phases[personal] = .failed("Sign in to keep syncing.") }
        case .firebase: loopFirebase()
        case .iCloud:
            phases[personal] = .starting
            cloud?.start(vault: personal, core: app.core) { [weak self] r in
                guard let self else { return }
                switch r {
                case .success: self.finished(personal)
                case .failure(let e): self.phases[personal] = Self.phase(for: e)
                }
            }
        }
    }
    func startShared() {
        guard running else { return }
        let shared = Set(app.library.vaults.filter { $0.kind == .shared }.map(\.id))
        for id in loops.keys where id != personal && (!shared.contains(id) || !app.core.isSignedIn()) {
            loops.removeValue(forKey: id)?.task.cancel()
            phases[id] = nil
        }
        guard app.core.isSignedIn() else { return }
        for id in shared where loops[id] == nil { loop(id) }
    }
    private static func phase(for e: Error) -> Phase {
        if case CoreError.Offline = e { return .offline }
        return .failed(e.userText ?? "Stopped")
    }

    /// Syncs, waits at the server for news, and starts over when something changed here.
    private func loop(_ vault: String) {
        let wake = Wake()
        phases[vault] = .starting
        let core = app.core
        let task = Task { [weak self] in
            var pause = 2.0
            while !Task.isCancelled {
                do {
                    try await core.syncWithServer(vaultId: vault, waitSecs: 0)
                    guard !Task.isCancelled, let self else { return }
                    self.finished(vault)
                    pause = 2
                    let waiting = Task { try await core.syncWithServer(vaultId: vault, waitSecs: 50) }
                    wake.onWake { waiting.cancel() }
                    let r = await withTaskCancellationHandler { await waiting.result } onCancel: { waiting.cancel() }
                    wake.onWake(nil)
                    if case .failure(let e) = r, e.userText != nil { throw e }
                } catch {
                    guard !Task.isCancelled, let self else { return }
                    self.phases[vault] = Self.phase(for: error)
                    if case CoreError.Login = error { self.app.account.sessionEnded(); return }
                    let nap = Task { [pause] in try? await Task.sleep(for: .seconds(pause)) }
                    wake.onWake { nap.cancel() }
                    await withTaskCancellationHandler { await nap.value } onCancel: { nap.cancel() }
                    wake.onWake(nil)
                    pause = min(pause * 2, 120)
                }
            }
        }
        loops[vault] = (task, wake)
    }

    /// `config` is what the Firebase console shows for a web app.
    public func setFirebaseProject(_ config: String) throws {
        if route == .firebase { throw SyncProblem.stopFirst }
        _ = try app.core.setFirebaseProject(config: config)
        firebase = try app.core.firebaseStatus()
    }
    /// `GoogleService-Info.plist`, which the Firebase console gives out for an Apple app. It names the
    /// client that Google's sign-in needs as well.
    public func setFirebaseProject(plist: Data) throws {
        struct Info: Decodable { let API_KEY, PROJECT_ID: String; let CLIENT_ID: String? }
        guard let i = try? PropertyListDecoder().decode(Info.self, from: plist) else { throw SyncProblem.notGoogles }
        try setFirebaseProject("apiKey: \"\(i.API_KEY)\", projectId: \"\(i.PROJECT_ID)\"")
        if let c = i.CLIENT_ID { googleClient = c }
    }
    /// `….apps.googleusercontent.com`
    public var googleClient: String? {
        get { (try? app.core.localPreference(name: "google-client")).flatMap { $0.isEmpty ? nil : $0 } }
        set { try? app.core.setLocalPreference(name: "google-client", value: newValue?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "") }
    }
    /// With an ID token of Google for a client of this project.
    public func signInToFirebase(_ idToken: String) async throws {
        let s = try await app.core.signInToFirebase(googleIdToken: idToken)
        (firebase, mustSignInToGoogle) = (s, false)
        guard route == .firebase else { return }
        stopPersonal()
        // Another account has another vault.
        if s.syncs { startPersonal() } else { leftFirebase() }
    }
    private func useFirebase() async throws {
        guard firebase?.uid.isEmpty == false else { throw SyncProblem.notSignedIn }
        // They can be large, and everybody shares the space.
        if isShared, let v = app.library.vault(personal), v.syncLogs { try app.core.updateVault(id: v.id, name: v.name, syncCredentials: v.syncCredentials, syncLogs: false) }
        stopPersonal()
        do {
            let s = try await app.core.startFirebaseSync(deviceLabel: app.services.deviceName, withKeychain: true)
            if let k = s.keychainSecret { app.services.writeSecret(Self.secretName(personal), k, shared: true) }
            if let k = s.recoveryKey { newRecoveryKey = k }
        } catch {
            startPersonal()
            throw error
        }
        route = .firebase
        try app.core.setLocalPreference(name: Self.lastRoute, value: route.rawValue)
        firebase = try app.core.firebaseStatus()
        app.library.refresh([])
        startPersonal()
    }
    private func leftFirebase() {
        stopPersonal()
        route = .off
        firebase = try? app.core.firebaseStatus()
        app.library.refresh([])
    }
    public func loadSessions() async throws {
        do {
            let s = try await app.core.firebaseSessions()
            if s != sessions { sessions = s }
        } catch {
            if route == .firebase { _ = endedElsewhere() }
            throw error
        }
    }
    /// Signs other devices out, and has them delete their copy of the vault if asked to.
    public func end(_ s: [FirebaseSession], erase: Bool) async throws {
        if let new = try await app.core.endFirebaseSessions(ids: s.map(\.id), erase: erase) { app.services.writeSecret(Self.secretName(personal), new, shared: true) }
        try await loadSessions()
        syncNow()
    }
    /// Another device deleted the data or signed this one out: the core stopped by itself.
    private func endedElsewhere() -> Bool {
        guard (try? app.core.localPreference(name: "sync")) != Route.firebase.rawValue else { return false }
        leftFirebase()
        return true
    }
    /// Everything stays on this device and in the database.
    public func signOutOfFirebase() async throws {
        try await app.core.leaveFirebase()
        if route == .firebase { leftFirebase() } else { firebase = try app.core.firebaseStatus() }
    }
    public func eraseFirebase() async throws {
        if route == .firebase { stopPersonal() }
        do { try await app.core.eraseFirebase() } catch { startPersonal(); throw error }
        leftFirebase()
    }
    /// Only for a project that many people share, and right after a sign-in to the same account.
    public func deleteFirebaseAccount() async throws {
        if route == .firebase { stopPersonal() }
        do { try await app.core.deleteFirebaseAccount() } catch {
            if !endedElsewhere() { startPersonal() }
            throw error
        }
        leftFirebase()
    }
    func returned() {
        if route == .firebase, isShared { syncNow() }
    }
    /// Seconds until the next look for news. Everybody who shares a project shares its daily allowance, and each look uses some of it.
    private func pause(locked: Bool) -> Double {
        if !isShared { return locked ? 4 : 20 }
        if !app.isActive { return 1800 }
        return locked ? 10 : 120
    }
    /// The code to type on a device that is already in; it hears of the request by itself.
    public func askOtherDevices() async throws -> String {
        let code = try await app.core.askToJoinFirebase(deviceLabel: app.services.deviceName)
        joinCode = code
        syncNow()
        return code
    }
    /// Without a code the device is sent away.
    public func answer(_ d: WaitingDevice, code: String?) async throws {
        try await app.core.answerWaitingDevice(id: d.id, code: code)
        waiting.removeAll { $0.id == d.id }
        syncNow()
    }
    /// Firestore tells nobody without a request by itself, so this asks now and then.
    private func loopFirebase() {
        let wake = Wake()
        phases[personal] = .starting
        let core = app.core
        let task = Task { [weak self] in
            var pause = 2.0
            while !Task.isCancelled {
                var nap = 0.0
                do {
                    let r = try await core.syncWithFirebase()
                    guard !Task.isCancelled, let self else { return }
                    if self.waiting != r.waiting { self.waiting = r.waiting }
                    for s in r.arrivals {
                        let text = "\(s.about.label) signed in to your account. If this was not you, sign it out in the settings under Devices."
                        self.app.report(text)
                        self.app.services.notify(title: "New Sign-In", body: text, sessionId: nil)
                    }
                    self.finished(personal)
                    pause = 2
                    nap = self.pause(locked: r.state == .locked)
                } catch {
                    guard !Task.isCancelled, let self else { return }
                    if self.endedElsewhere() { return self.app.report(error) }
                    self.phases[personal] = Self.phase(for: error)
                    if case CoreError.Login = error { self.mustSignInToGoogle = true; return }
                    (nap, pause) = (pause, min(pause * 2, 120))
                }
                let sleep = Task { [nap] in try? await Task.sleep(for: .seconds(nap)) }
                wake.onWake { sleep.cancel() }
                await withTaskCancellationHandler { await sleep.value } onCancel: { sleep.cancel() }
                wake.onWake(nil)
            }
        }
        loops[personal] = (task, wake)
    }
    public func syncNow() {
        loops.values.forEach { $0.wake.wake() }
        if route == .iCloud { cloud?.syncNow() }
    }
    @ObservationIgnored private var pushing: Task<Void, Never>?
    /// Several changes in a row travel together.
    func changed() {
        guard running, route != .off || !loops.isEmpty else { return }
        pushing?.cancel()
        pushing = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(600))
            guard !Task.isCancelled, let self else { return }
            for (id, l) in self.loops where (try? self.app.core.hasPendingRecords(vaultId: id)) == true {
                self.phases[id] = .syncing
                l.wake.wake()
            }
            if self.route == .iCloud, (try? self.app.core.hasPendingRecords(vaultId: personal)) == true { self.cloud?.push() }
        }
    }

    private func finished(_ id: String) {
        app.library.refresh([])
        guard let v = app.library.vault(id) else { return }
        let s = app.services
        switch v.state {
        case .active:
            if id == personal, let key = s.readSecret("new-vault-key", shared: false) {
                s.writeSecret(Self.secretName(id), key, shared: true)
                newRecoveryKey = s.readSecret("new-recovery-key", shared: false).map { String(decoding: $0, as: UTF8.self) }
                s.writeSecret("new-vault-key", nil, shared: false)
                s.writeSecret("new-recovery-key", nil, shared: false)
            }
            if id == personal { joinCode = nil }
            phases[id] = .upToDate
            lastSync = Date()
        case .locked:
            if id == personal {
                // Another device was first; its key counts.
                s.writeSecret("new-vault-key", nil, shared: false)
                s.writeSecret("new-recovery-key", nil, shared: false)
            }
            if unlockFromKeychain(id) { finished(id); syncNow() } else { phases[id] = .locked }
        case .creating: phases[id] = .syncing
        case .off: phases[id] = .off
        }
    }
    static func secretName(_ vault: String) -> String { "vault-key-" + vault }
    static func memberName(_ vault: String) -> String { "member-" + vault }

    private func unlockFromKeychain(_ id: String) -> Bool {
        let s = app.services
        if let key = s.readSecret(Self.secretName(id), shared: true), (try? app.core.unlockWithKeychain(vaultId: id, secret: key, deviceLabel: s.deviceName)) != nil { return true }
        if let c = s.readSecret(Self.memberName(id), shared: id != personal), (try? app.core.useMemberCredential(vaultId: id, credential: c)) != nil { return app.reloadedVault(id)?.state == .active }
        return false
    }
    public func unlock(_ id: String, recoveryKey: String) throws {
        try app.core.unlockWithRecoveryKey(vaultId: id, text: recoveryKey, deviceLabel: app.services.deviceName)
        opened(id)
    }
    public func unlock(_ id: String, passphrase: String) throws {
        try app.core.unlockWithPassphrase(vaultId: id, passphrase: passphrase, deviceLabel: app.services.deviceName)
        opened(id)
    }
    private func opened(_ id: String) {
        finished(id)
        syncNow()
    }
    /// Another device of the user lets this one in: it gets the request, and the code that is shown here
    /// must be typed there. The vault opens with the next round after that.
    public func requestAccess(_ id: String) throws -> (request: Data, code: String) {
        let r = try app.core.requestAccess(vaultId: id, deviceLabel: app.services.deviceName, memberId: nil)
        app.services.writeSecret(Self.memberName(id), r.credential, shared: false)
        return (r.record, r.code)
    }
    public func approve(_ request: Data, code: String, in id: String) throws {
        try app.core.approveAccess(vaultId: id, request: request, code: code)
        changed()
    }
    /// Shuts out a lost device. New records use a new key.
    public func revoke(_ holder: KeyHolder, in id: String) throws {
        if let new = try app.core.revokeAccess(vaultId: id, holderId: holder.id) { app.services.writeSecret(Self.secretName(id), new, shared: true) }
        changed()
    }
    public func makeRecoveryKey(_ id: String) throws -> String {
        defer { changed() }
        return try app.core.newRecoveryKey(vaultId: id)
    }
}

public enum SyncProblem: LocalizedError {
    case noICloud, notSignedIn, stopFirst, notGoogles
    public var errorDescription: String? {
        switch self {
        case .noICloud: "This device is not signed in to iCloud. Sign in in the system settings, or sync with an account of this app instead."
        case .notSignedIn: "Sign in first."
        case .stopFirst: "Stop syncing first."
        case .notGoogles: "This is not the file GoogleService-Info.plist of a Firebase project."
        }
    }
}

private final class Wake: @unchecked Sendable {
    private let lock = NSLock()
    private var action: (@Sendable () -> Void)?
    private var early = false
    func onWake(_ f: (@Sendable () -> Void)?) {
        let now = lock.withLock {
            action = f
            defer { if f != nil { early = false } }
            return early && f != nil
        }
        if now { f?() }
    }
    func wake() {
        let f = lock.withLock {
            if action == nil { early = true }
            return action
        }
        f?()
    }
}

/// The account on the app's own server. Optional: only needed without iCloud, for shared vaults and
/// for shared terminals.
@MainActor @Observable
public final class AccountCenter {
    public private(set) var info: AccountInfo?
    public private(set) var signedIn = false
    public private(set) var directory: KeyDirectory?
    /// Signed out from elsewhere, or expired.
    public private(set) var mustSignInAgain = false
    /// Shown when joining a vault: the owner types it in.
    public var joinCode: (vault: String, code: String)?
    @ObservationIgnored unowned let app: AppModel
    /// `nil` until the server's address is configured.
    public let server: URL?
    init(app: AppModel, server: URL?) { (self.app, self.server) = (app, server) }

    public var isConfigured: Bool { server != nil }
    private let tokenName = "account-token"

    func start() {
        guard let server else { return }
        let token = app.services.readSecret(tokenName, shared: false).map { String(decoding: $0, as: UTF8.self) }
        try? app.core.useServer(url: server.absoluteString, token: token)
        signedIn = app.core.isSignedIn()
        if signedIn { Task { try? await refresh() } }
    }
    public func refresh() async throws {
        do {
            info = try await app.core.account()
            try await app.core.refreshSharedVaults()
        } catch {
            if case CoreError.Login = error { sessionEnded() }
            throw error
        }
        app.library.refresh([.host, .group])
        app.sync.startShared()
    }
    func sessionEnded() {
        (signedIn, info, mustSignInAgain) = (false, nil, true)
        app.services.writeSecret(tokenName, nil, shared: false)
        if let server { try? app.core.useServer(url: server.absoluteString, token: nil) }
    }
    /// While signed in, this adds another way to sign in to the same account.
    public func signIn(_ provider: LoginProvider, idToken: String, nonce: String, code: String? = nil) async throws {
        let r = try await app.core.signIn(provider: provider, idToken: idToken, nonce: nonce, code: code, device: app.services.deviceName)
        if let t = r.token { app.services.writeSecret(tokenName, Data(t.utf8), shared: false) }
        (signedIn, mustSignInAgain) = (true, false)
        try await refresh()
        if app.sync.route == .server { app.sync.pause(); app.sync.start() }
    }
    public func signOut() async throws {
        try await app.core.signOut()
        app.services.writeSecret(tokenName, nil, shared: false)
        (signedIn, info, directory) = (false, nil, nil)
        if app.sync.route == .server { try await app.sync.use(.off) }
        app.sync.startShared()
    }
    /// Deletes everything on the server. What is on this device stays. Returns false if Apple could
    /// not be told, so the user should remove the app in their Apple Account settings.
    public func delete() async throws -> Bool {
        let told = try await app.core.deleteAccount()
        app.services.writeSecret(tokenName, nil, shared: false)
        (signedIn, info, directory) = (false, nil, nil)
        if app.sync.route == .server { try await app.sync.use(.off) }
        app.sync.startShared()
        return told
    }
    public func remove(_ p: LoginProvider) async throws { try await app.core.removeLogin(provider: p); try await refresh() }
    public func end(_ s: AccountSession) async throws { try await app.core.endSession(id: s.id); try await refresh() }

    public func createVault(_ name: String, myName: String) async throws {
        let v = try await app.core.createSharedVault(name: name, myName: myName, deviceLabel: app.services.deviceName)
        app.services.writeSecret(SyncCenter.secretName(v.vaultId), v.keychainSecret, shared: true)
        app.sync.newRecoveryKey = v.recoveryKey
        app.library.refresh([.host, .group])
        app.sync.startShared()
    }
    public func join(_ link: String, myName: String) async throws {
        let v = try await app.core.joinSharedVault(link: link, myName: myName, deviceLabel: app.services.deviceName)
        app.services.writeSecret(SyncCenter.memberName(v.vaultId), v.credential, shared: true)
        joinCode = (vault: v.vaultId, code: v.code)
        app.library.refresh([])
        app.sync.startShared()
    }
    public func leave(_ id: String) async throws {
        try await app.core.leaveSharedVault(vaultId: id)
        app.services.writeSecret(SyncCenter.memberName(id), nil, shared: true)
        app.services.writeSecret(SyncCenter.secretName(id), nil, shared: true)
        app.library.refresh([.host, .group, .key, .identity, .snippet, .snippetFolder, .portRule, .workspace, .theme])
        app.sync.startShared()
    }

    public func loadDirectory() async throws { directory = try await app.core.keyDirectory() }
    public func claim(_ name: String, ca: String?) async throws { try await app.core.claimDirectoryName(name: name, ca: ca); try await loadDirectory() }
    public func publish(_ k: SshKey) async throws { _ = try await app.core.publishKey(publicKey: k.publicKey, label: k.label, certificate: k.certificate); try await loadDirectory() }
    public func unpublish(_ k: PublishedKey) async throws { try await app.core.unpublishKey(id: k.id); try await loadDirectory() }
    public func giveUpName() async throws { try await app.core.giveUpDirectoryName(); directory = nil }
}
