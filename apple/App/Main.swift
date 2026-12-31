import AppLogic
import SwiftUI

@main
struct MainApp: App {
    #if os(macOS)
    @NSApplicationDelegateAdaptor private var delegate: Delegate
    #else
    @UIApplicationDelegateAdaptor private var delegate: Delegate
    #endif
    @State private var launcher = Launcher.shared

    var body: some Scene {
        WindowGroup(id: "main") {
            WindowRoot(launcher: launcher)
        }
        #if os(macOS)
        .defaultSize(width: 1320, height: 860)
        #endif
        .commands { AppCommands(launcher: launcher) }
        #if os(macOS)
        Settings {
            if let app = launcher.app { SettingsView().environment(app).accented(app.preferences).chosenAppearance(app.preferences).roomy().frame(width: 940, height: 760) }
        }
        MenuBarExtra("\(Product.name) tunnels", systemImage: "arrow.left.arrow.right", isInserted: .constant((launcher.app?.tunnels.running.isEmpty) == false)) {
            if let app = launcher.app { TunnelMenu().environment(app) }
        }
        #endif
    }
}

@MainActor @Observable
final class Launcher {
    static let shared = Launcher()
    private(set) var app: AppModel?
    private(set) var problem: String?
    @ObservationIgnored private(set) var iCloud: ICloud?
    @ObservationIgnored private let services: PlatformServices = isDemo ? DemoServices() : Services()
    /// Links that arrived before there was a window.
    var pendingLinks: [URL] = []
    var front: WindowModel?
    @ObservationIgnored private var started = false

    init() { open() }
    func open() {
        do {
            let folder: URL
            let key: Data
            if isDemo {
                folder = FileManager.default.temporaryDirectory.appending(path: "demo-\(UUID().uuidString)")
                key = Data(repeating: 7, count: 32)
            } else {
                folder = Product.folder.appending(path: "Vault")
                key = try Keychain.databaseKey()
                iCloud = ICloud(container: Product.iCloudContainer)
            }
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            #if os(iOS)
            // Readable after the first unlock, so that a running session can go on under the lock screen.
            try (folder as NSURL).setResourceValue(URLFileProtection.completeUntilFirstUserAuthentication, forKey: .fileProtectionKey)
            #endif
            #if os(macOS) && DIRECT
            let (local, start) = (true, FileManager.default.homeDirectoryForCurrentUser)
            #elseif os(macOS)
            let (local, start) = (false, URL.downloadsDirectory)
            #else
            let (local, start) = (false, URL.documentsDirectory)
            #endif
            var setup = AppModel.Setup(
                databasePath: folder.appending(path: "vault.db").path, databaseKey: key, services: services, keys: SystemKeys(), cloud: iCloud,
                server: isDemo ? nil : Product.server, hasLocalTerminal: local, localStart: start)
            setup.hubProgram = { p in Bundle.main.url(forResource: "hub-\(p)", withExtension: "gz").flatMap { try? Data(contentsOf: $0) } }
            let app = try AppModel(setup)
            app.sync.sharedProject = Product.sharedProject
            #if os(macOS) && DIRECT
            // The path changes with every login, so it is looked up again at every start.
            let agent = try app.core.localPreference(name: "use_system_agent") != "off" ? ProcessInfo.processInfo.environment["SSH_AUTH_SOCK"] : nil
            try app.core.setLocalPreference(name: "system_agent", value: agent ?? "")
            #endif
            if isDemo { try Demo.fill(app) }
            app.onSessionClosed = { TerminalViews.shared.remove($0) }
            app.onTerminalCommand = { command, session, window in Self.onScreen(command, session, window) }
            app.onSessionsChanged = { [weak app] in if let app { Activities.shared.update(app) } }
            app.onDataChanged = { [weak app] in if let app { ServedHosts.update(app) } }
            #if os(iOS)
            app.transfers.onStart = { [weak app] in if let app { Activities.shared.carry(app) } }
            #endif
            TerminalViews.shared.perform = { [weak self] c, s in
                guard let w = s.flatMap({ s in app.windows.first { $0.tabs.contains { $0.terminal?.sessions[s.id] != nil } } }) ?? self?.front else { return }
                if let s, w.session?.id != s.id { w.activate(s.id) }
                w.perform(c)
            }
            (services as? Services)?.onOpenSession = { id in
                app.show(id)
                #if os(macOS)
                NSApp.activate()
                #endif
            }
            (self.app, problem) = (app, nil)
        } catch { problem = error.userText ?? "The data could not be opened." }
    }
    /// Once there is a window to show questions in.
    func start() {
        guard !started, let app else { return }
        started = true
        Activities.shared.clean()
        app.start()
        SharedHosts.update(app)
        ServedHosts.update(app)
        ServedHosts.look()
        Task { await Plan.shared.watch() }
        AppShortcuts.updateAppShortcutParameters()
    }
    private static func onScreen(_ c: AppCommand, _ s: Session, _ w: WindowModel) {
        guard let v = TerminalViews.shared.existing(s) else { return }
        let marks = "This needs shell integration: turn it on in the host's settings."
        switch c {
        case .clear: v.clear()
        case .selectOutput: if !v.selectSemanticCommandOutput() { w.app.report(marks) }
        case .previousPrompt: if !v.goToPrompt(false) { w.app.report("There is no earlier prompt.") }
        case .nextPrompt: _ = v.goToPrompt(true)
        case .findNext, .findPrevious: FindModel.shared.step(c == .findNext)
        default: break
        }
    }
    /// `scheme://open?link=…` for shared terminals and invitations, `ssh://…`, `scheme://host/<id>` from widgets.
    func handle(_ url: URL, in w: WindowModel) {
        guard let app else { return }
        if url.scheme == "ssh" {
            if let t = QuickTarget(url.absoluteString) { w.linkTarget = t }
            return
        }
        let link: String
        if url.scheme == Product.scheme {
            if url.host() == "host" { if app.library.host(url.lastPathComponent) != nil { w.openHost(url.lastPathComponent) }; return }
            if url.host() == "home" { w.select(nil); return }
            guard let l = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first(where: { $0.name == "link" })?.value else { return }
            link = l
        } else { link = url.absoluteString }
        // Only links of our own server mean something here.
        guard let u = URL(string: link), let server = Product.server, u.host() == server.host() else { return app.report("This link does not belong to \(Product.name).") }
        if u.path().hasPrefix("/s/") { w.open(.watched(link)) } else if u.path().hasPrefix("/i/") { w.invitation = link }
    }
}

let isDemo: Bool = {
    #if DEBUG
    ProcessInfo.processInfo.arguments.contains("-demo")
    #else
    false
    #endif
}()

#if os(macOS)
final class Delegate: NSObject, NSApplicationDelegate {
    func applicationDidBecomeActive(_ n: Notification) { Launcher.shared.app?.becameActive(); ServedHosts.look() }
    func applicationDidResignActive(_ n: Notification) { Launcher.shared.app?.resignedActive() }
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard let app = Launcher.shared.app, app.preferences.confirmClose else { return .terminateNow }
        let busy = app.sessions.filter { $0.state == .connected && $0.running != nil }.count
        guard busy > 0 else { return .terminateNow }
        let a = NSAlert()
        a.messageText = busy == 1 ? "A command is still running. Quit anyway?" : "\(busy) commands are still running. Quit anyway?"
        a.addButton(withTitle: "Quit")
        a.addButton(withTitle: "Cancel")
        return a.runModal() == .alertFirstButtonReturn ? .terminateNow : .terminateCancel
    }
    func applicationWillTerminate(_ n: Notification) { Launcher.shared.app?.core.finishLogs() }
    /// Tunnels keep running without a window; the menu bar shows them.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
}
#else
final class Delegate: NSObject, UIApplicationDelegate {
    func application(_ a: UIApplication, didFinishLaunchingWithOptions o: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        // CloudKit announces changes silently.
        a.registerForRemoteNotifications()
        return true
    }
}
#endif

struct WindowRoot: View {
    let launcher: Launcher
    @State private var window: WindowModel?
    @Environment(\.scenePhase) private var phase

    var body: some View {
        ZStack {
            if let app = launcher.app, let window {
                RootView().roomy().environment(app).environment(window)
            } else if let p = launcher.problem {
                ContentUnavailableView {
                    Label("Your Data Is Locked", systemImage: "lock.trianglebadge.exclamationmark")
                } description: { Text(p) } actions: { Button("Try Again") { launcher.open(); make() } }
            } else { ProgressView() }
        }
        .overlay(alignment: .bottom) { UpdateBanner() }
        .onAppear(perform: make)
        .onDisappear {
            if let window, let app = launcher.app { app.close(window) }
            window = nil
        }
        .onOpenURL { url in if let window { launcher.handle(url, in: window) } else { launcher.pendingLinks.append(url) } }
        .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { a in if let u = a.webpageURL, let window { launcher.handle(u, in: window) } }
        #if os(iOS)
        .onChange(of: phase) { _, new in
            switch new {
            case .active:
                launcher.front = window
                if let app = launcher.app { app.becameActive(); Activities.shared.becameActive(app); ServedHosts.look() }
            case .inactive: launcher.app?.resignedActive()
            case .background: if !UIApplication.shared.connectedScenes.contains(where: { $0.activationState == .foregroundActive }) {
                guard let app = launcher.app else { return }
                app.enteredBackground()
                Activities.shared.enteredBackground(app)
            }
            @unknown default: break
            }
        }
        #endif
    }
    private func make() {
        guard window == nil, let app = launcher.app else { return }
        let w = app.makeWindow()
        window = w
        launcher.front = w
        launcher.start()
        Updater.shared.start()
        app.restoreTabs(in: w)
        launcher.pendingLinks.forEach { launcher.handle($0, in: w) }
        launcher.pendingLinks = []
    }
}

struct AppCommands: Commands {
    let launcher: Launcher
    @Environment(\.openWindow) private var openWindow

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button("New Window") { openWindow(id: "main") }.keyboardShortcut("n", modifiers: .command)
            items(launcher.app?.hasLocalTerminal == true ? [.newTab, .newLocalTerminal, .reopenTab] : [.newTab, .reopenTab])
            Divider()
            items([.closePane, .closeTab])
        }
        #if os(iOS)
        CommandGroup(replacing: .appSettings) { items([.settings]) }
        #endif
        #if os(macOS)
        if Updater.enabled {
            CommandGroup(after: .appInfo) {
                Button("Check for Updates…") { Task { await Updater.shared.look(asked: true) } }
            }
        }
        #endif
        CommandGroup(after: .textEditing) {
            items([.palette])
            Divider()
            items([.find, .findNext, .findPrevious])
        }
        CommandMenu("Terminal") {
            items([.clear, .selectOutput, .previousPrompt, .nextPrompt])
            Divider()
            items([.biggerText, .smallerText, .normalText])
            Divider()
            items([.typePassword, .snippets, .history, .suggestCommand, .explainOutput])
            Divider()
            items([.uploadFile, .openFiles, .record, .share, .reconnect])
            Divider()
            items([.lock])
        }
        CommandMenu("Panes") {
            items([.splitRight, .splitDown])
            Divider()
            items([.nextPane, .previousPane, .paneLeft, .paneRight, .paneUp, .paneDown])
            Divider()
            items([.focusMode, .broadcast, .saveWorkspace, .sidePanel])
        }
        CommandMenu("Tabs") {
            items([.nextTab, .previousTab])
            Divider()
            items([.tab1, .tab2, .tab3, .tab4, .tab5, .tab6, .tab7, .tab8, .lastTab])
        }
    }
    @ViewBuilder private func items(_ list: [AppCommand]) -> some View {
        ForEach(list) { c in
            Button(c.title) { launcher.front?.perform(c) }
                .shortcut(launcher.app?.preferences.shortcuts[c])
                .disabled(launcher.app?.isAvailable(c) != true || c.needsTerminal && launcher.front?.session == nil && !(c == .closePane && launcher.front?.tab != nil))
        }
    }
}

extension View {
    @ViewBuilder func shortcut(_ c: KeyCombo?) -> some View {
        if let c, let k = c.equivalent { keyboardShortcut(k, modifiers: c.eventModifiers) } else { self }
    }
}
extension KeyCombo {
    var equivalent: KeyEquivalent? {
        switch key {
        case "left": .leftArrow
        case "right": .rightArrow
        case "up": .upArrow
        case "down": .downArrow
        case "return": .return
        case "tab": .tab
        case "escape": .escape
        case "space": .space
        case "delete": .delete
        default: key.count == 1 ? KeyEquivalent(Character(key)) : nil
        }
    }
    var eventModifiers: EventModifiers {
        var m: EventModifiers = []
        if modifiers.contains(.command) { m.insert(.command) }
        if modifiers.contains(.shift) { m.insert(.shift) }
        if modifiers.contains(.option) { m.insert(.option) }
        if modifiers.contains(.control) { m.insert(.control) }
        return m
    }
}
