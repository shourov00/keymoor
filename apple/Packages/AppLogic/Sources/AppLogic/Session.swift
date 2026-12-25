import CoreKit
import Foundation
import Observation

@MainActor
public protocol TerminalSurface: AnyObject {
    var size: PtySize { get }
    var applicationCursor: Bool { get }
    var bracketedPaste: Bool { get }
    var visibleText: String { get }
    func focus()
}

public final class OutputGate: @unchecked Sendable {
    private let lock = NSLock()
    private var sink: (@Sendable (Data) -> Void)?
    private var waiting = Data()
    private var fresh = false

    func push(_ d: Data) -> Bool {
        // Under the lock, so that nothing overtakes what was waiting.
        lock.withLock {
            if let sink { sink(d) } else { waiting = (waiting + d).suffix(4 << 20) }
            defer { fresh = true }
            return !fresh
        }
    }
    /// The sink is called on background threads. Pass `nil` when the view goes away.
    public func attach(_ s: (@Sendable (Data) -> Void)?) {
        lock.withLock {
            sink = s
            if let s, !waiting.isEmpty {
                s(waiting)
                waiting = Data()
            }
        }
    }
    func seen() { lock.withLock { fresh = false } }
}

public enum SessionSource: Hashable, Sendable {
    case host(String)
    case local
    case watched(String)
}

public enum SessionDot: Int, Comparable, Sendable {
    case none, busy, unread, needsInput, failed
    public static func < (a: Self, b: Self) -> Bool { a.rawValue < b.rawValue }
}

@MainActor @Observable
public final class Session: Identifiable {
    public struct Start: Equatable, Sendable {
        public var command: String?
        public var directory: String?
        public var startup: String?
        public init(command: String? = nil, directory: String? = nil, startup: String? = nil) { (self.command, self.directory, self.startup) = (command, directory, startup) }
    }
    public struct Sharing: Equatable {
        public var link: String
        public var people: [Participant] = []
        public var controller: UInt32?
        public var asking: [Participant] = []
    }
    public struct Watching: Equatable {
        public var people: [Participant] = []
        public var controller: UInt32?
        public var me: UInt32 = 0
        public var size: PtySize?
        public var inControl: Bool { controller == me && me != 0 }
    }

    public nonisolated let id = UUID()
    public let source: SessionSource
    public let start: Start
    public var name: String
    public private(set) var state = SessionState.connecting(attempt: 0)
    public private(set) var steps: [(kind: StepKind, text: String)] = []
    public private(set) var windowTitle = ""
    public private(set) var directory: String?
    public private(set) var unread = false
    /// Notified, rang or is waiting for an answer while nobody looked.
    public private(set) var calledFor = false
    public private(set) var program: (state: ProgramState, app: String, message: String)?
    public private(set) var progress: UInt8?
    public private(set) var isRecording = false
    public private(set) var asksPassword = false
    public private(set) var running: (command: String?, since: Date)?
    public private(set) var lastExit: Int32?
    public internal(set) var sharing: Sharing?
    public private(set) var watching: Watching?
    public private(set) var error: String?
    public private(set) var suggestions: [Suggestion] = []
    public var chosenSuggestion: Int?
    var color: String?
    public var zoom = 0.0
    public var themeId: String?

    public let output = OutputGate()
    @ObservationIgnored public weak var surface: TerminalSurface?
    @ObservationIgnored var isVisible = false
    @ObservationIgnored unowned let app: AppModel
    @ObservationIgnored private(set) var terminal: Terminal?
    @ObservationIgnored private var watched: WatchedTerminal?
    @ObservationIgnored private var size = PtySize(cols: 80, rows: 24, pixelWidth: 0, pixelHeight: 0)
    @ObservationIgnored private var suggesting: Task<Void, Never>?
    @ObservationIgnored private var events: SessionEvents?

    init(app: AppModel, source: SessionSource, name: String, start: Start = .init()) {
        (self.app, self.source, self.name, self.start) = (app, source, name, start)
    }

    public var preferences: Preferences { app.preferences }
    public var hostId: String? { if case .host(let h) = source { h } else { nil } }
    public var title: String { name.isEmpty ? windowTitle : name }
    public var isWatched: Bool { if case .watched = source { true } else { false } }
    public var dot: SessionDot {
        if case .failed = state { return .failed }
        if calledFor || program?.state == .blocked { return .needsInput }
        if program?.state == .error { return .failed }
        if unread { return .unread }
        return program?.state == .working || progress != nil ? .busy : .none
    }

    func open() {
        let events = SessionEvents(self)
        self.events = events
        steps = []
        error = nil
        switch source {
        case .host(let id):
            let asker = ConnectionAsker(app.prompts, session: self.id) { [weak self] kind, text in self?.steps.append((kind: kind, text: text)) }
            let o = TerminalOptions(size: size, command: start.command, directory: start.directory, startup: start.startup, plain: start.command != nil)
            do { terminal = try app.core.openTerminal(hostId: id, options: o, prompts: asker, events: events) } catch { fail(error) }
        case .local:
            terminal = app.core.openLocalTerminal(options: .init(size: size, program: nil, directory: start.directory), events: events)
            if let text = start.command ?? start.startup { terminal?.write(data: Data((text + "\r").utf8)) }
        case .watched(let link):
            watching = .init()
            Task {
                do { self.watched = try await app.core.joinTerminal(link: link, name: app.guestName, events: events) } catch { self.fail(error) }
            }
        }
        isRecording = terminal?.isRecording() ?? false
    }
    private func fail(_ e: Error) {
        error = e.userText
        state = e.userText == nil ? .closed : .failed(reason: e.userText!)
    }
    public func reconnect() {
        if state == .closed || terminal == nil { disconnect(); open() } else { terminal?.reconnect() }
    }
    public func close() {
        disconnect()
        app.onSessionClosed?(id)
    }
    private func disconnect() {
        app.prompts.cancelAll(for: id)
        suggesting?.cancel()
        terminal?.close()
        watched?.leave()
        (terminal, watched, sharing) = (nil, nil, nil)
    }
    /// After the app was in the background: a dead connection is replaced at once.
    func wake() { if let t = terminal, state == .connected, hostId != nil { Task { _ = await t.check() } } }

    /// Keys and pastes from the view. Returns what was sent, for the other panes.
    public func type(_ data: Data) {
        app.typed(data, in: self)
    }
    func send(_ data: Data) {
        if let watched { return watched.write(data: data) }
        terminal?.write(data: data)
        calledFor = false
        if app.preferences.suggestions, app.preferences.suggestWhileTyping { updateSuggestions() }
    }
    /// What the terminal itself replies to a program's question. Never typed into other panes.
    public func answer(_ data: Data) { if watched == nil { terminal?.write(data: data) } }
    public func press(_ key: BarKey, control: Bool = false, option: Bool = false) {
        if let b = key.bytes(application: surface?.applicationCursor ?? false, control: control, option: option) { type(Data(b)) }
    }
    /// Pastes as one piece, so the shell does not run each line by itself.
    public func paste(_ text: String) {
        let clean = text.replacingOccurrences(of: "\r\n", with: "\r").replacingOccurrences(of: "\n", with: "\r")
        // The end mark inside the text would let it escape the brackets.
        let safe = clean.replacingOccurrences(of: "\u{1b}[201~", with: "").replacingOccurrences(of: "\u{1b}[200~", with: "")
        type(Data((surface?.bracketedPaste == true ? "\u{1b}[200~\(safe)\u{1b}[201~" : safe).utf8))
    }
    public func resized(_ s: PtySize) {
        guard s != size, s.cols > 1, s.rows > 1 else { return }
        size = s
        terminal?.resize(size: s)
    }
    public func typePassword() -> Bool { terminal?.typePassword() ?? false }
    /// Takes over what the server's own shell remembers. Returns how many commands were new.
    public func importHistory() async throws -> Int { Int(try await terminal?.importHistory() ?? 0) }
    public func sendBreak() { terminal?.sendBreak() }

    public func updateSuggestions() {
        suggesting?.cancel()
        suggesting = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(70))
            guard !Task.isCancelled, let t = self?.terminal else { return }
            let found = await t.suggestions()
            guard !Task.isCancelled, let self else { return }
            self.suggestions = Array(found.prefix(8))
            self.chosenSuggestion = nil
        }
    }
    public func hideSuggestions() {
        suggesting?.cancel()
        (suggestions, chosenSuggestion) = ([], nil)
    }
    public func moveSuggestion(_ by: Int) {
        guard !suggestions.isEmpty else { return }
        let next = (chosenSuggestion ?? (by > 0 ? -1 : suggestions.count)) + by
        chosenSuggestion = suggestions.indices.contains(next) ? next : nil
    }
    public func accept(_ s: Suggestion, run: Bool = false) {
        terminal?.accept(suggestion: s, run: run)
        hideSuggestions()
        // The rest of a path can be completed right away.
        if !run, s.kind == .folder { updateSuggestions() }
    }

    public func toggleRecording() {
        if isRecording { _ = terminal?.stopRecording() } else { terminal?.startRecording() }
        isRecording = terminal?.isRecording() ?? false
    }
    public func upload(_ file: URL) async throws {
        guard let t = terminal else { return }
        paste(try await t.uploadForPaste(localPath: file.path) + " ")
    }
    public func share(openControl: Bool) async throws {
        guard let t = terminal, let events else { return }
        let link = try await t.startSharing(openControl: openControl, events: events)
        if sharing == nil { sharing = .init(link: link) } else { sharing?.link = link }
    }
    public func stopSharing() {
        terminal?.stopSharing()
        sharing = nil
    }
    public func giveControl(_ guest: UInt32?) {
        terminal?.giveControl(guest: guest)
        sharing?.asking.removeAll { $0.id == guest }
    }
    public func decline(_ guest: UInt32) { sharing?.asking.removeAll { $0.id == guest } }
    public func sendAway(_ guest: UInt32) { terminal?.sendGuestAway(guest: guest) }
    public func askControl() { watched?.askControl() }
    public func giveBackControl() { watched?.giveBack() }

    func setVisible(_ v: Bool) {
        isVisible = v
        if v {
            (unread, calledFor) = (false, false)
            output.seen()
        }
    }
    fileprivate func gotOutput() { if isVisible { output.seen() } else { unread = true } }
    fileprivate func got(_ s: SessionState) {
        state = s
        isRecording = terminal?.isRecording() ?? false
        switch s {
        case .connected: steps = []
        case .ended, .failed, .closed:
            (progress, program, running, asksPassword) = (nil, nil, nil, false)
            hideSuggestions()
            if case .failed(let reason) = s, !isVisible { app.notify(self, title: title, body: reason) }
        default: break
        }
        app.sessionChanged(self)
    }
    fileprivate func got(_ e: ShellEvent) {
        switch e {
        case .title(let t): windowTitle = t
        case .directory(let d): directory = d
        case .commandStart(let c): running = (command: c, since: Date())
        case .commandEnd(let code):
            // Worth a message only if it took a while.
            if let r = running, Date().timeIntervalSince(r.since) > 15, !isVisible, app.preferences.notifyWhenDone {
                calledFor = true
                app.notify(self, title: code ?? 0 == 0 ? "Finished" : "Failed (\(code ?? 0))", body: r.command ?? title)
            }
            (lastExit, running, progress) = (code, nil, nil)
        case .notification(let t, let body):
            if !isVisible { calledFor = true }
            app.notify(self, title: t.isEmpty ? title : t, body: body)
        case .status(let state, let app, let message, let p):
            let was = program?.state
            program = state == .clear || state == .idle ? nil : (state: state, app: app, message: message)
            progress = p
            if !isVisible, state != was, state == .blocked || state == .done || state == .error {
                calledFor = state != .done
                if state == .done { unread = true }
                self.app.notify(self, title: app.isEmpty ? title : app, body: message.isEmpty ? (state == .blocked ? "Needs your input" : state == .done ? "Finished" : "Failed") : message)
            }
        case .progress(let p): progress = p
        case .promptStart, .promptEnd, .statusQuery: break
        }
    }
    fileprivate func got(asking: Bool) { asksPassword = asking }
    public func rang() {
        guard !isVisible, app.preferences.bellNotifies else { return }
        calledFor = true
    }
    fileprivate func got(people: [Participant], controller: UInt32?) {
        if sharing == nil { sharing = .init(link: terminal?.sharingLink() ?? "") }
        sharing?.people = people
        sharing?.controller = controller
        sharing?.asking.removeAll { a in a.id == controller || !people.contains(a) }
    }
    fileprivate func got(request: Participant) {
        guard sharing?.asking.contains(request) == false else { return }
        sharing?.asking.append(request)
        app.notify(self, title: title, body: "\(request.name) asks to type")
    }
    fileprivate func sharingEnded(_ reason: String?) {
        sharing = nil
        if let reason { app.report(reason) }
    }
    fileprivate func welcome(_ t: String) {
        name = t
        got(.connected)
    }
    fileprivate func watching(_ change: (inout Watching) -> Void) { if watching != nil { change(&watching!) } }
    fileprivate func watchEnded(_ reason: String?) { got(.ended(code: nil, signal: reason)) }
}

private final class SessionEvents: TerminalEvents, SharingEvents, WatchEvents, @unchecked Sendable {
    private weak var session: Session?
    private let gate: OutputGate
    @MainActor init(_ s: Session) { (session, gate) = (s, s.output) }

    private func main(_ f: @escaping @MainActor (Session) -> Void) {
        // The main queue keeps the order, which separate tasks would not promise.
        DispatchQueue.main.async { MainActor.assumeIsolated { if let s = self.session { f(s) } } }
    }
    func output(data: Data) { if gate.push(data) { main { $0.gotOutput() } } }
    func state(state: SessionState) { main { $0.got(state) } }
    func shell(event: ShellEvent) { main { $0.got(event) } }
    func passwordPrompt(asking: Bool) { main { $0.got(asking: asking) } }

    func participants(list: [Participant], controller: UInt32?) { main { $0.got(people: list, controller: controller) } }
    func controlRequested(guest: Participant) { main { $0.got(request: guest) } }

    func welcome(title: String) { main { $0.welcome(title) } }
    func size(columns: UInt16, rows: UInt16) { main { s in s.watching { $0.size = .init(cols: columns, rows: rows, pixelWidth: 0, pixelHeight: 0) } } }
    func participants(list: [Participant], controller: UInt32?, me: UInt32) { main { s in s.watching { ($0.people, $0.controller, $0.me) = (list, controller, me) } } }
    func ended(reason: String?) { main { s in s.isWatched ? s.watchEnded(reason) : s.sharingEnded(reason) } }
}
