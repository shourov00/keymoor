import CoreKit
import Foundation
import Observation

/// Foundation has a `Process` of its own.
public typealias ServerProcess = CoreKit.Process

public enum DashboardPage: String, CaseIterable, Sendable, Identifiable {
    case overview, containers, logs, web, logins, services, security
    public var id: String { rawValue }
    public var title: String {
        switch self {
        case .overview: "Overview"
        case .containers: "Containers"
        case .logs: "Logs"
        case .web: "Web Traffic"
        case .logins: "Logins"
        case .services: "Services"
        case .security: "Security"
        }
    }
}

/// A server that is looked at. Its numbers of the last hour stay while the app runs; on the server
/// nothing runs unless its page is on the screen.
@MainActor @Observable
public final class ServerWatch: Identifiable {
    public enum State: Equatable { case connecting, live, ended(String) }
    public struct Moment: Sendable { public let at: Date; public let sample: Sample }
    static let kept: TimeInterval = 3600
    static let interval = 3.0

    public nonisolated let id: String
    public private(set) var state = State.connecting
    public private(set) var facts: ServerFacts?
    public private(set) var samples: [Moment] = []
    public private(set) var isRoot = false
    public private(set) var places: LogPlaces?
    public var webLog: LogSource?
    @ObservationIgnored unowned let app: AppModel
    /// What a page read the last time, to show it at once when the page is opened again.
    @ObservationIgnored public var remembered: [AnyHashable: Any] = [:]
    @ObservationIgnored private var link: Inspector?
    @ObservationIgnored private var live: Watch?
    /// Tells the events of an earlier run from those of the present one.
    @ObservationIgnored private var run = 0
    @ObservationIgnored private var lookers = 0
    @ObservationIgnored private var tries = 0
    @ObservationIgnored private var later: Task<Void, Never>?
    @ObservationIgnored private var engine: ContainerWatch?

    init(app: AppModel, host: String) { (self.app, id) = (app, host) }

    /// Kept while the app runs, so that its numbers of the last minutes are there when the page opens again.
    public var containers: ContainerWatch {
        if let engine { return engine }
        let e = ContainerWatch(self)
        engine = e
        return e
    }

    public var inspector: Inspector {
        if let link { return link }
        let l = app.core.inspect(hostId: id, prompts: ConnectionAsker(app.prompts))
        link = l
        return l
    }
    /// A page shows live numbers from now on. Each call needs one of `rest`.
    public func look() {
        lookers += 1
        later?.cancel()
        if let live, state == .live || state == .connecting { live.setInterval(seconds: Self.interval) } else { connect() }
    }
    /// The connection is kept for a while.
    public func rest() {
        lookers = max(0, lookers - 1)
        guard lookers == 0 else { return }
        live?.setInterval(seconds: nil)
        later?.cancel()
        later = Task { [weak self] in
            try? await Task.sleep(for: .seconds(300))
            if !Task.isCancelled { self?.close() }
        }
    }
    public func connect() {
        later?.cancel()
        live?.stop()
        run += 1
        state = .connecting
        live = inspector.watch(seconds: Self.interval, events: Events(self, run))
    }
    public func close() {
        later?.cancel()
        live?.stop()
        run += 1
        (live, link, isRoot, places, state) = (nil, nil, false, nil, .ended(""))
    }
    public func setRoot(_ on: Bool) async throws {
        if on { try await inspector.becomeRoot() } else { inspector.giveUpRoot() }
        (isRoot, places) = (on, nil)
    }
    @discardableResult
    public func findLogs() async throws -> LogPlaces {
        let p = try await inspector.logs()
        places = p
        return p
    }

    private func took(_ s: Sample, _ n: Int) {
        guard n == run else { return }
        let now = Date()
        tries = 0
        state = .live
        if let first = samples.first, now.timeIntervalSince(first.at) > Self.kept { samples.removeAll { now.timeIntervalSince($0.at) > Self.kept } }
        samples.append(.init(at: now, sample: s))
    }
    private func ended(_ problem: String?, _ n: Int) {
        guard n == run else { return }
        live = nil
        state = .ended(problem.map { $0.prefix(1).uppercased() + $0.dropFirst() } ?? "")
        // A lost connection comes back by itself; other problems wait for the user.
        guard lookers > 0, !samples.isEmpty, tries < 6 else { return }
        tries += 1
        later = Task { [weak self, tries] in
            try? await Task.sleep(for: .seconds(pow(2, Double(tries))))
            if !Task.isCancelled, let self, self.lookers > 0 { self.connect() }
        }
    }
    private final class Events: SampleEvents, @unchecked Sendable {
        private weak var to: ServerWatch?
        private let run: Int
        init(_ to: ServerWatch, _ run: Int) { (self.to, self.run) = (to, run) }
        func facts(facts: ServerFacts) { Task { @MainActor in if self.to?.run == self.run { self.to?.facts = facts } } }
        func sample(sample: Sample) { Task { @MainActor in self.to?.took(sample, self.run) } }
        func ended(problem: String?) { Task { @MainActor in self.to?.ended(problem, self.run) } }
    }
}

@MainActor @Observable
public final class LogReader {
    public enum State: Equatable { case opening, live, ended }
    public struct Line: Identifiable, Sendable { public let id: Int; public let line: LogLine }
    public static let kept = 10_000
    public static let found = 2_000

    public let source: LogSource
    public private(set) var state = State.opening
    public private(set) var lines: [Line] = []
    public private(set) var problem = ""
    public var isPaused = false { didSet { if !isPaused { flush() } } }
    /// What a search through the whole log brought up; it stands in for the live lines.
    public private(set) var search: (text: String, lines: [Line])?
    @ObservationIgnored private let server: ServerWatch
    @ObservationIgnored private var watch: Watch?
    @ObservationIgnored private var run = 0
    @ObservationIgnored private var serial = 0
    @ObservationIgnored private var waiting: [Line] = []

    public init(_ server: ServerWatch, _ source: LogSource) { (self.server, self.source) = (server, source) }

    public func start() {
        stop()
        run += 1
        (state, lines, waiting, problem) = (.opening, [], [], "")
        let many = if case .containers = source { true } else { false }
        watch = server.inspector.followLog(source: source, lines: many ? 200 : 500, events: Events(self, run))
    }
    /// Only from the screen: the log stays as it is.
    public func clear() { (lines, waiting, search) = ([], [], nil) }
    public func stop() {
        run += 1
        watch?.stop()
        watch = nil
    }
    public func find(_ text: String) async throws {
        let l = try await server.inspector.searchLog(source: source, text: text, lines: UInt32(Self.found))
        search = (text, l.enumerated().map { Line(id: -$0.offset - 1, line: $0.element) })
    }
    public func backToLive() { search = nil }

    public static func filter(_ lines: [Line], level: LogLevel?, text: String) -> [Line] {
        let q = text.trimmingCharacters(in: .whitespaces)
        if level == nil, q.isEmpty { return lines }
        return lines.filter { l in
            (level == nil || l.line.level == .error || level == .warning && l.line.level == .warning)
                && (q.isEmpty || l.line.text.range(of: q, options: .caseInsensitive) != nil || l.line.program?.range(of: q, options: .caseInsensitive) != nil)
        }
    }
    private func took(_ new: [LogLine], _ n: Int) {
        guard n == run else { return }
        state = .live
        waiting += new.map { serial += 1; return Line(id: serial, line: $0) }
        if waiting.count > Self.kept { waiting = waiting.suffix(Self.kept) }
        if !isPaused { flush() }
    }
    private func flush() {
        guard !waiting.isEmpty else { return }
        lines = Array((lines + waiting).suffix(Self.kept))
        waiting = []
    }
    /// Lines come in bursts; the screen takes them ten times a second at most.
    private final class Events: LogEvents, @unchecked Sendable {
        private weak var to: LogReader?
        private let run: Int
        private let lock = NSLock()
        private var held: [LogLine] = []
        init(_ to: LogReader, _ run: Int) { (self.to, self.run) = (to, run) }
        func lines(lines: [LogLine]) {
            let first = lock.withLock {
                defer { held += lines }
                return held.isEmpty
            }
            guard first else { return }
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(100))
                self.give()
            }
        }
        @MainActor private func give() {
            let l = lock.withLock {
                defer { held = [] }
                return held
            }
            if !l.isEmpty { to?.took(l, run) }
        }
        func notice(text: String) { Task { @MainActor in if self.to?.run == self.run { self.to?.problem = text } } }
        func ended(problem: String?) {
            Task { @MainActor in
                self.give()
                guard let to = self.to, to.run == self.run else { return }
                to.state = .ended
                if let problem { to.problem = problem }
            }
        }
    }
}

extension AppModel {
    public func server(_ host: String) -> ServerWatch {
        if let s = servers[host] { return s }
        let s = ServerWatch(app: self, host: host)
        servers[host] = s
        return s
    }
}
extension WindowModel {
    public func showDashboard(_ host: String?, page: DashboardPage = .overview, log: LogSource? = nil) {
        (dashboardHost, dashboardPage, dashboardLog) = (host, page, log)
        section = .dashboard
        select(nil)
    }
}

public enum Words {
    /// `Int` ends the app on numbers that are none, such as 0 / 0.
    private static func whole(_ v: Double) -> Int { Int(exactly: v.rounded()) ?? 0 }
    public static func percent(_ v: Double) -> String { v < 10 && v.truncatingRemainder(dividingBy: 1) != 0 ? String(format: "%.1f%%", v) : "\(whole(v))%" }
    /// Never rounded up to a perfect record.
    public static func uptime(_ v: Double?) -> String {
        guard let v else { return "–" }
        return v >= 100 ? "100%" : String(format: v < 99 ? "%.1f%%" : "%.2f%%", (v * 100).rounded(.down) / 100)
    }
    public static func milliseconds(_ v: Double) -> String {
        v == 0 ? "0 ms" : v >= 1000 ? String(format: v < 9950 ? "%.1f s" : "%.0f s", v / 1000) : v < 10 ? String(format: "%.1f ms", v) : "\(whole(v)) ms"
    }
    public static func seconds(_ v: Double?) -> String { v.map { $0 < 1 ? "\(whole($0 * 1000)) ms" : String(format: $0 < 10 ? "%.1f s" : "%.0f s", $0) } ?? "–" }
    public static func duration(_ seconds: Double) -> String {
        let s = whole(max(0, seconds).rounded(.down))
        func two(_ a: Int, _ an: String, _ b: Int, _ bn: String) -> String { b > 0 ? "\(a) \(an) \(b) \(bn)" : "\(a) \(an)" }
        return switch s {
        case ..<60: "\(s) s"
        case ..<3600: "\(s / 60) min"
        case ..<86400: two(s / 3600, "h", s % 3600 / 60, "min")
        default: s < 864_000 ? two(s / 86400, s < 172_800 ? "day" : "days", s % 86400 / 3600, "h") : "\(s / 86400) days"
        }
    }
    /// `minute`, `5 minutes`; to follow the word "every".
    public static func every(_ s: Int) -> String {
        switch s {
        case 60: "minute"
        case ..<120: "\(s) seconds"
        case 3600: "hour"
        case ..<7200: "\(s / 60) minutes"
        case 86400: "day"
        case ..<172_800: "\(s / 3600) hours"
        default: "\(s / 86400) days"
        }
    }
    public static func count(_ n: Int, _ one: String, _ many: String? = nil) -> String { "\(n.formatted()) \(n == 1 ? one : many ?? one + "s")" }
    public static func sentence(_ t: String) -> String { t.prefix(1).uppercased() + t.dropFirst() }
}
