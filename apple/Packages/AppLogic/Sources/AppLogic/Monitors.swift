import CoreKit
import Foundation
import Observation

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

public enum MonitorKind: String, Codable, CaseIterable, Sendable {
    case web, port, ping, dns, heartbeat, server
    public var title: String {
        switch self {
        case .web: "Website"
        case .port: "Port"
        case .ping: "Ping"
        case .dns: "DNS Name"
        case .heartbeat: "Job That Calls In"
        case .server: "Server"
        }
    }
    public var symbol: String {
        switch self {
        case .web: "globe"
        case .port: "network"
        case .ping: "dot.radiowaves.right"
        case .dns: "signpost.right"
        case .heartbeat: "heart.text.square"
        case .server: "server.rack"
        }
    }
    public var calls: Bool { self == .heartbeat || self == .server }
}
public struct MonitorLimits: Codable, Equatable, Sendable {
    /// Percent; 0 switches one off.
    public var cpu = 90.0, memory = 90.0, disk = 90.0
    public var minutes = 5
    public init() {}
}
public struct MonitorConfig: Codable, Equatable, Sendable {
    public var kind: MonitorKind
    public var name = ""
    public var every = 60
    public var timeout = 10
    public var tries = 2
    public var remind = 0
    /// `nil` tells everyone.
    public var channels: [Int]?
    public var paused = false
    public var quietUntil = 0

    public var url: String?
    public var method: String?
    public var headers: [[String]]?
    public var body: String?
    public var expect: String?
    public var contains: String?
    public var lacks: String?
    public var follow: Bool?
    public var ignoreCertificate: Bool?
    public var certificateDays: Int?
    /// An address, or for a server the id of the saved host.
    public var host: String?
    public var port: Int?
    public var record: String?
    public var server: String?
    public var grace: Int?
    public var limits: MonitorLimits?
    /// A server also tells who logs in and how it is locked.
    public var security: Bool?
    /// A server also tells when a container that ran stops or fails its health check.
    public var containers: Bool?

    public init(_ kind: MonitorKind) {
        self.kind = kind
        switch kind {
        case .web: (url, method, headers, body, expect, contains, lacks, follow, ignoreCertificate, certificateDays) = ("", "GET", [], "", "", "", "", true, false, 14)
        case .port: (host, port) = ("", 0)
        case .ping: host = ""
        case .dns: (host, record, server, expect) = ("", "A", "", "")
        case .heartbeat: (grace, every) = (3600, 86400)
        case .server: (limits, tries, security) = (.init(), 1, false)
        }
    }
    public var guess: String {
        switch kind {
        case .web: (url ?? "").replacingOccurrences(of: "https?://", with: "", options: .regularExpression).components(separatedBy: "/")[0]
        case .port, .ping, .dns: host ?? ""
        case .heartbeat, .server: ""
        }
    }
    public var target: String {
        switch kind {
        case .web: (url ?? "").replacingOccurrences(of: "^https?://|/$", with: "", options: .regularExpression)
        case .port: "\(host ?? ""):\(port ?? 0)"
        case .ping: host ?? ""
        case .dns: "\(host ?? "") \(record ?? "")"
        case .heartbeat, .server: ""
        }
    }
    public var isComplete: Bool {
        func has(_ t: String?) -> Bool { t?.trimmingCharacters(in: .whitespaces).isEmpty == false }
        return switch kind {
        case .web: has(url)
        case .port: has(host) && (1...65535).contains(port ?? 0)
        case .ping, .dns: has(host)
        case .heartbeat, .server: has(name)
        }
    }
    public var tidied: Self {
        var c = self
        c.name = name.trimmingCharacters(in: .whitespaces)
        if c.name.isEmpty { c.name = guess }
        if let u = url?.trimmingCharacters(in: .whitespaces) { c.url = u.range(of: "^https?://", options: [.regularExpression, .caseInsensitive]) == nil ? "https://" + u : u }
        return c
    }
}

public struct Beat: Decodable, Equatable, Sendable {
    public enum Result: Int, Sendable { case down, up, unsure }
    public let at: Date
    public let result: Result
    /// Milliseconds.
    public let took: Double?
    public init(from d: Decoder) throws {
        var c = try d.unkeyedContainer()
        at = Date(timeIntervalSince1970: try c.decode(Double.self))
        result = Result(rawValue: try c.decode(Int.self)) ?? .unsure
        took = try c.decodeIfPresent(Double.self)
    }
}
public struct Monitor: Decodable, Identifiable, Equatable, Sendable {
    public enum State: String, Decodable, Sendable { case waiting, up, unsure, down, paused }
    public struct Trouble: Decodable, Equatable, Sendable { public let kind, reason: String; public let began: Double }
    public struct Certificate: Decodable, Equatable, Sendable { public let until: Double; public let issuer: String }
    public struct Facts: Decodable, Equatable, Sendable { public let system: String }
    public struct Numbers: Decodable, Equatable, Sendable {
        public struct Cpu: Decodable, Equatable, Sendable { public let used: Double }
        public struct Memory: Decodable, Equatable, Sendable { public let used, total: UInt64 }
        public let cpu: Cpu
        public let memory: Memory
        public let load: [Double]
    }
    public struct Container: Decodable, Equatable, Sendable {
        public let name, state, status: String
        public var isWrong: Bool { state == "running" ? status.contains("(unhealthy)") : ["exited", "dead", "restarting"].contains(state) }
    }
    /// `kind` is `list`, `missing` when the server has no Docker, or `closed` when it may not be asked.
    public struct ContainerReport: Decodable, Equatable, Sendable {
        public let kind: String
        public let list: [Container]?
    }
    public let id: Int
    public let config: MonitorConfig
    /// The secret part of the address that a job or a server calls.
    public let token: String?
    public let state: State
    public let since: Double
    public let reason: String
    public let beats: [Beat]
    public let troubles: [Trouble]
    public let day, month: Double?
    public let certificate: Certificate?
    public let facts: Facts?
    public let sample: Numbers?
    public let containerReport: ContainerReport?
    private enum Keys: String, CodingKey { case id, token, state, since, reason, beats, troubles, day, month, certificate, facts, sample, containerReport }
    public init(from d: Decoder) throws {
        config = try .init(from: d)
        let c = try d.container(keyedBy: Keys.self)
        id = try c.decode(Int.self, forKey: .id)
        token = try c.decodeIfPresent(String.self, forKey: .token)
        state = try c.decodeIfPresent(State.self, forKey: .state) ?? .waiting
        since = try c.decodeIfPresent(Double.self, forKey: .since) ?? 0
        reason = try c.decodeIfPresent(String.self, forKey: .reason) ?? ""
        beats = try c.decode([Beat].self, forKey: .beats)
        troubles = try c.decode([Trouble].self, forKey: .troubles)
        (day, month) = (try c.decodeIfPresent(Double.self, forKey: .day), try c.decodeIfPresent(Double.self, forKey: .month))
        certificate = try c.decodeIfPresent(Certificate.self, forKey: .certificate)
        facts = try c.decodeIfPresent(Facts.self, forKey: .facts)
        sample = try c.decodeIfPresent(Numbers.self, forKey: .sample)
        containerReport = try? c.decodeIfPresent(ContainerReport.self, forKey: .containerReport)
    }
    public enum Tone: Sendable { case none, ok, warn, bad }
    public var tone: Tone { state == .down ? .bad : !troubles.isEmpty || state == .unsure ? .warn : state == .up ? .ok : .none }
    var rank: Int { state == .down ? 0 : tone == .warn ? 1 : state == .paused ? 3 : 2 }
    public var lastAnswer: Double? { beats.last { $0.took != nil }?.took }
    public func status(now: Date = .init()) -> String {
        let t = Words.duration(now.timeIntervalSince1970 - since)
        return switch state {
        case .down: "Down for \(t)"
        case .unsure: "Failed once, looking again"
        case .paused: "Paused"
        case .waiting: config.kind == .heartbeat ? "Waiting for the first call" : config.kind == .server ? "Waiting for the first numbers" : "Checking"
        case .up: troubles.first.map { Words.sentence($0.reason).trimmingCharacters(in: .init(charactersIn: ".")) } ?? "Up for \(t)"
        }
    }
}
public struct MonitorHistory: Decodable, Sendable {
    public struct Point: Decodable, Sendable { public let at: Double; public let up, down: Int; public let ms, slowest: Double? }
    public struct Numbers: Decodable, Sendable { public let at, cpu, cpuTop, memory, memoryTop, disk, load, received, sent: Double }
    public struct Incident: Decodable, Sendable { public let kind, reason: String; public let began: Double; public let ended: Double? }
    public struct Uptime: Decodable, Sendable { public let day, week, month, quarter, year: Double? }
    public struct Day: Decodable, Sendable { public let at: Double; public let up, down: Int }
    public let step: Double
    public let points: [Point]
    public let numbers: [Numbers]
    public let incidents: [Incident]
    public let uptime: Uptime
    public let days: [Day]
}
public struct SecurityWatch: Decodable, Sendable {
    public struct Found: Decodable, Sendable { public let id, level, title, text: String }
    public struct Event: Decodable, Sendable { public let at: Double; public let level, title, text: String }
    public let at: Double?
    public let findings: [Found]?
    public let events: [Event]
    public let failedDay, failedWeek: Int
}

public struct Channel: Codable, Identifiable, Equatable, Sendable {
    public enum Kind: String, Codable, CaseIterable, Sendable {
        case push, email, telegram, slack, discord, ntfy, webhook
        public var title: String {
            switch self {
            case .push: "Browser or Home Screen app"
            case .ntfy: "ntfy"
            default: rawValue.prefix(1).uppercased() + rawValue.dropFirst()
            }
        }
    }
    public var id = 0
    public var kind: Kind
    public var name: String
    public var on = true
    public var problem: String?
    // Which of these are used depends on the kind.
    public var to, from, host, security, user, password: String?
    public var port: Int?
    public var token, chat, url: String?
    public init(_ kind: Kind) {
        self.kind = kind
        name = kind.title
        if kind == .email { (to, from, host, security, user, password, port) = ("", "", "", "tls", "", "", 465) }
        if kind == .telegram { (token, chat) = ("", "") }
        if kind == .ntfy { (url, token) = ("", "") }
        if kind == .slack || kind == .discord || kind == .webhook { url = "" }
    }
}

public enum HubProblem: LocalizedError, Equatable {
    case address, insecure, wrongKey, signedOut, offline, failed(String)
    public var errorDescription: String? {
        switch self {
        case .address: "This is not the address that the hub shows. It starts with https:// and has a key at the end."
        case .insecure: "The hub needs an address with https:// when it is outside your own network. Otherwise its key could be read on the way."
        case .wrongKey: "The hub does not accept this key."
        case .signedOut: "The hub does not know this device any more. Connect again."
        case .offline: "The hub cannot be reached."
        case .failed(let t): Words.sentence(t)
        }
    }
}

@MainActor @Observable
public final class Monitors: Identifiable {
    /// Empty for the first hub, whose settings have no suffix.
    public nonisolated let id: String
    public private(set) var hub: URL?
    /// The host that the hub is on if this app reaches it through SSH. `hub` is then its address on that host.
    public private(set) var server: String?
    public var installing: String?
    public private(set) var list: [Monitor]?
    public private(set) var channels: [Channel]?
    public private(set) var problem: HubProblem?
    /// How other machines reach the hub, if someone told it.
    public private(set) var publicAddress: String?
    public var open: Int?
    public var settingUp: String?
    public var deleting: Monitor?
    public private(set) var isUninstalling = false
    @ObservationIgnored unowned let app: AppModel
    @ObservationIgnored private var cookie: String?
    @ObservationIgnored private var polling: Task<Void, Never>?
    @ObservationIgnored private var lookers = 0
    @ObservationIgnored private let network: URLSession
    @ObservationIgnored private var door: Door?
    /// The login failed or was cancelled. Trying it every few seconds would lock the user out of the server.
    public private(set) var waitsForUser = false

    init(app: AppModel, id: String = "") {
        (self.app, self.id) = (app, id)
        let c = URLSessionConfiguration.ephemeral
        (c.httpShouldSetCookies, c.httpCookieAcceptPolicy, c.timeoutIntervalForRequest) = (false, .never, 20)
        c.urlCache = nil
        network = URLSession(configuration: c, delegate: NoRedirects(), delegateQueue: nil)
        hub = (try? app.core.localPreference(name: setting("hub"))).flatMap { URL(string: $0) }
        cookie = app.services.readSecret(setting(Self.secret), shared: false).map { String(decoding: $0, as: UTF8.self) }
        if cookie == nil { hub = nil }
        server = hub == nil ? nil : (try? app.core.localPreference(name: setting("hub-server"))).flatMap { $0.isEmpty ? nil : $0 }
        if let server, let port = hub?.port { door = app.core.door(hostId: server, port: UInt16(port)) }
    }
    private static let secret = "hub-session"
    private func setting(_ name: String) -> String { id.isEmpty ? name : "\(name)-\(id)" }
    public var title: String { server.map { app.library.host($0)?.value.title ?? "A deleted host" } ?? hub?.host ?? "New Hub" }
    public var tone: Monitor.Tone {
        if problem != nil { return .bad }
        guard let list, !list.isEmpty else { return .none }
        return down > 0 ? .bad : list.contains { $0.tone == .warn } ? .warn : .ok
    }
    public var down: Int { list?.filter { $0.state == .down }.count ?? 0 }
    public func monitor(host: String) -> Monitor? { list?.first { $0.config.kind == .server && $0.config.host == host } }

    static func parse(_ link: String) throws -> (hub: URL, key: String) {
        let t = link.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let c = URLComponents(string: t), let scheme = c.scheme?.lowercased(), scheme == "https" || scheme == "http", let host = c.host, !host.isEmpty,
            let key = c.fragment.flatMap({ $0.hasPrefix("key=") ? String($0.dropFirst(4)) : nil }), !key.isEmpty
        else { throw HubProblem.address }
        if scheme == "http", !isNear(host) { throw HubProblem.insecure }
        var u = URLComponents()
        (u.scheme, u.host, u.port) = (scheme, host, c.port)
        guard let url = u.url else { throw HubProblem.address }
        return (url, key)
    }
    /// On this device or in the user's own network.
    static func isNear(_ host: String) -> Bool {
        let h = host.trimmingCharacters(in: .init(charactersIn: "[]")).lowercased()
        if h == "localhost" || h == "::1" || h.hasSuffix(".local") || h.hasPrefix("fe80:") || h.contains(":") && (h.hasPrefix("fd") || h.hasPrefix("fc")) { return true }
        let n = h.split(separator: ".", omittingEmptySubsequences: false).map { UInt8($0) }
        guard n.count == 4, let a = n[0], let b = n[1], n[2] != nil, n[3] != nil else { return false }
        return a == 127 || a == 10 || a == 192 && b == 168 || a == 172 && (16...31).contains(b) || a == 169 && b == 254
    }
    public func connect(_ link: String) async throws {
        let (url, key) = try Self.parse(link)
        try await signIn(url, key: key, server: nil)
    }
    private func signIn(_ url: URL, key: String, server: String?) async throws {
        struct SignIn: Encodable { let key, label: String }
        let door = server.map { app.core.door(hostId: $0, port: UInt16(url.port ?? 80)) }
        let (_, set) = try await send(url, "session", "POST", Self.encoder.encode(SignIn(key: key, label: app.services.deviceName)), cookie: nil, through: door)
        guard let c = set?.split(separator: ";").first, c.hasPrefix("hub=") else { throw HubProblem.failed("this is not a hub") }
        app.services.writeSecret(setting(Self.secret), Data(c.utf8), shared: false)
        try app.core.setLocalPreference(name: setting("hub"), value: url.absoluteString)
        try app.core.setLocalPreference(name: setting("hub-server"), value: server ?? "")
        (hub, cookie, problem, list, channels) = (url, String(c), nil, nil, nil)
        (self.server, self.door, waitsForUser) = (server, door, false)
        app.hubs.save()
        try await refresh()
        try await refreshChannels()
        start()
    }
    /// Forgets the hub first: a server that is down would hold this up until the connection times out.
    public func disconnect() async {
        let (hub, cookie, door) = (hub, cookie, door)
        self.door = nil
        forget()
        guard let hub, let cookie else { return }
        if let door {
            _ = try? await door.ask(method: "DELETE", path: "/api/session", headers: ["Origin": hub.absoluteString, "Cookie": cookie], body: Data(), prompts: NobodyToAsk())
            await door.close()
        } else { _ = try? await ask(hub, "session", "DELETE", nil, cookie) }
    }
    private func forget() {
        polling?.cancel()
        polling = nil
        app.services.writeSecret(setting(Self.secret), nil, shared: false)
        try? app.core.setLocalPreference(name: setting("hub"), value: "")
        try? app.core.setLocalPreference(name: setting("hub-server"), value: "")
        closeDoor()
        (hub, cookie, list, channels, open, publicAddress) = (nil, nil, nil, nil, nil, nil)
        (server, door, problem, waitsForUser) = (nil, nil, nil, false)
        app.hubs.left(self)
    }
    private func closeDoor() { if let door { Task { await door.close() } } }

    public enum InstallStep: Equatable, Sendable { case connecting, sending(Double), starting, signingIn }
    private final class Sending: InstallEvents, @unchecked Sendable {
        let step: @MainActor (InstallStep) -> Void
        init(_ step: @escaping @MainActor (InstallStep) -> Void) { self.step = step }
        func sent(done: UInt64, total: UInt64) { Task { @MainActor in self.step(done < total ? .sending(Double(done) / Double(max(total, 1))) : .starting) } }
    }
    /// An inspector of its own, so that a server's page does not turn to administrator rights by itself.
    private func inspector(_ host: String) -> Inspector { app.core.inspect(hostId: host, prompts: ConnectionAsker(app.prompts)) }
    public func hub(on host: String) async throws -> HubOnServer { try await inspector(host).hub() }
    public func hasUpdate() async -> Bool {
        guard let server, let h = try? await app.core.inspect(hostId: server, prompts: NobodyToAsk()).hub(), let build = h.build, let new = app.hubProgram(h.processor) else { return false }
        return hubBuild(program: new) != build
    }
    /// Puts the hub on a server, or this app's version in place of the one there, and signs this device in.
    public func install(on host: String, step: @escaping @MainActor (InstallStep) -> Void) async throws {
        step(.connecting)
        let i = inspector(host), found = try await i.hub()
        if let p = found.problem { throw HubProblem.failed(p) }
        guard let program = app.hubProgram(found.processor) else { throw HubProblem.failed("this copy of the app was built without the monitor for servers (scripts/build-hub.sh)") }
        try await i.becomeRoot()
        step(.sending(0))
        let a = try await i.installHub(program: program, events: Sending(step))
        step(.signingIn)
        try await signIn(host, a)
    }
    public func join(_ host: String, step: @escaping @MainActor (InstallStep) -> Void) async throws {
        step(.connecting)
        let i = inspector(host)
        try await i.becomeRoot()
        let a = try await i.hubAccess()
        step(.signingIn)
        try await signIn(host, a)
    }
    private func signIn(_ host: String, _ a: HubAccess) async throws {
        guard let url = URL(string: "http://127.0.0.1:\(a.port)") else { throw HubProblem.address }
        try await signIn(url, key: a.key, server: host)
        try await refresh()
        try await refreshChannels()
        start()
    }
    /// Takes the hub off its server, with everything it knows.
    public func uninstall() async throws {
        guard let server, !isUninstalling else { return }
        isUninstalling = true
        defer { isUninstalling = false }
        let i = inspector(server)
        try await i.becomeRoot()
        try await i.removeHub()
        forget()
    }
    /// The hub as a server reaches it; nothing if it cannot.
    public func address(from host: String) -> String? { publicAddress ?? (server == nil || server == host ? hub?.absoluteString : nil) }
    public func tryAgain() async {
        waitsForUser = false
        try? await refresh()
        if channels == nil { try? await refreshChannels() }
    }

    private static let encoder: JSONEncoder = { let e = JSONEncoder(); e.keyEncodingStrategy = .convertToSnakeCase; return e }()
    private static let decoder: JSONDecoder = { let d = JSONDecoder(); d.keyDecodingStrategy = .convertFromSnakeCase; return d }()
    private struct Nothing: Encodable {}

    @discardableResult
    private func call(_ path: String, _ method: String = "GET", _ body: (some Encodable)? = Nothing?.none) async throws -> Data {
        guard let hub, let cookie else { throw HubProblem.signedOut }
        do { return try await send(hub, path, method, body.map { try Self.encoder.encode($0) }, cookie: cookie).0 } catch HubProblem.signedOut {
            // Unless somebody connected again meanwhile.
            if self.cookie == cookie {
                let name = title
                forget()
                problem = .signedOut
                if !app.hubs.connected.isEmpty { app.report("The monitor on \(name) does not know this device any more. Add the server again.") }
            }
            throw HubProblem.signedOut
        }
    }
    private func send(_ hub: URL, _ path: String, _ method: String, _ body: Data?, cookie: String?) async throws -> (Data, String?) { try await send(hub, path, method, body, cookie: cookie, through: door) }
    private func send(_ hub: URL, _ path: String, _ method: String, _ body: Data?, cookie: String?, through door: Door?) async throws -> (Data, String?) {
        let (data, status, set) = if let door { try await ask(door, hub, path, method, body, cookie) } else { try await ask(hub, path, method, body, cookie) }
        if (200..<300).contains(status) { return (data, set) }
        struct Said: Decodable { let error: String }
        let said = try? JSONDecoder().decode(Said.self, from: data).error
        switch status {
        case 401: throw HubProblem.signedOut
        case 403 where cookie == nil: throw HubProblem.wrongKey
        case 502, 503, 504: throw HubProblem.offline
        default: throw HubProblem.failed(said ?? "the hub answered with \(status)")
        }
    }
    private func ask(_ door: Door, _ hub: URL, _ path: String, _ method: String, _ body: Data?, _ cookie: String?) async throws -> (Data, Int, String?) {
        if waitsForUser { throw problem ?? HubProblem.offline }
        var h = ["Origin": hub.absoluteString]
        if body != nil { h["Content-Type"] = "application/json" }
        if let cookie { h["Cookie"] = cookie }
        // Without anyone looking, a question for a password would come out of nowhere.
        let prompts: ConnectionPrompts = lookers > 0 || cookie == nil ? ConnectionAsker(app.prompts) : NobodyToAsk()
        do {
            let a = try await door.ask(method: method, path: "/api/" + path, headers: h, body: body ?? Data(), prompts: prompts)
            return (a.body, Int(a.status), a.headers["set-cookie"])
        } catch {
            if Task.isCancelled || error is CancellationError { throw CancellationError() }
            switch error {
            case CoreError.Cancelled, CoreError.Login: waitsForUser = cookie != nil
            default: break
            }
            if case CoreError.Cancelled = error { throw HubProblem.failed("the app is not logged in to the server that the hub is on") }
            throw HubProblem.failed(error.userText ?? "the connection was stopped")
        }
    }
    private func ask(_ hub: URL, _ path: String, _ method: String, _ body: Data?, _ cookie: String?) async throws -> (Data, Int, String?) {
        guard let url = URL(string: hub.absoluteString + "/api/" + path) else { throw HubProblem.address }
        var q = URLRequest(url: url)
        (q.httpMethod, q.httpBody) = (method, body)
        // The hub takes changes only from its own page, or from someone who says so on purpose.
        q.setValue(hub.absoluteString, forHTTPHeaderField: "Origin")
        if body != nil { q.setValue("application/json", forHTTPHeaderField: "Content-Type") }
        if let cookie { q.setValue(cookie, forHTTPHeaderField: "Cookie") }
        let data: Data, response: URLResponse
        do { (data, response) = try await network.data(for: q) } catch {
            if Task.isCancelled { throw CancellationError() }
            throw HubProblem.offline
        }
        guard let r = response as? HTTPURLResponse else { throw HubProblem.offline }
        return (data, r.statusCode, r.value(forHTTPHeaderField: "Set-Cookie"))
    }
    private final class NoRedirects: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
        func urlSession(_ s: URLSession, task: URLSessionTask, willPerformHTTPRedirection r: HTTPURLResponse, newRequest: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) { completionHandler(nil) }
    }

    func start() {
        guard polling == nil, hub != nil else { return }
        polling = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                try? await self.refresh()
                // Now and then for the mark in the sidebar, often while it is on the screen.
                let end = Date(timeIntervalSinceNow: 30)
                while !Task.isCancelled, Date() < end {
                    try? await Task.sleep(for: .seconds(5))
                    if self.lookers > 0 { break }
                }
            }
        }
    }
    func pause() {
        polling?.cancel()
        polling = nil
        // The system cuts it anyway while the app sleeps.
        closeDoor()
    }
    public func look() { lookers += 1; wake() }
    public func rest() { lookers = max(0, lookers - 1) }
    func takeLookers(of other: Monitors) {
        (lookers, other.lookers) = (lookers + other.lookers, 0)
        if lookers > 0 { wake() }
    }
    private func wake() {
        waitsForUser = false
        guard hub != nil else { return }
        Task { try? await refresh(); if channels == nil { try? await refreshChannels() } }
    }

    public func refresh() async throws {
        struct Answer: Decodable { let monitors: [Monitor]; let address: String; let `public`: Bool }
        // An answer may come after the user left this hub.
        let asked = cookie
        do {
            let r = try Self.decoder.decode(Answer.self, from: try await call("monitors"))
            guard cookie == asked else { return }
            let new = r.monitors.sorted { $0.rank != $1.rank ? $0.rank < $1.rank : $0.config.name.localizedStandardCompare($1.config.name) == .orderedAscending }
            if let list { tell(from: list, to: new) }
            if list != new { list = new }
            publicAddress = r.public ? r.address : nil
            problem = nil
        } catch let e as HubProblem {
            if cookie == asked { problem = e }
            throw e
        } catch is DecodingError {
            problem = .failed("the hub is of another version than this app")
            throw problem!
        }
    }
    private func tell(from old: [Monitor], to new: [Monitor]) {
        guard app.hubs.notifies else { return }
        let before = Dictionary(old.map { ($0.id, $0) }) { a, _ in a }
        for m in new where Double(m.config.quietUntil) < Date().timeIntervalSince1970 {
            guard let b = before[m.id] else { continue }
            if m.state == .down, b.state != .down {
                app.services.notify(title: "\(m.config.name) is down", body: Words.sentence(m.reason) + ".", sessionId: nil)
            } else if m.state == .up, b.state == .down {
                app.services.notify(title: "\(m.config.name) is back", body: "It was down for \(Words.duration(m.since - b.since)).", sessionId: nil)
            }
            for t in m.troubles where m.state != .down && !b.troubles.contains(where: { $0.kind == t.kind }) { app.services.notify(title: "\(m.config.name) needs a look", body: Words.sentence(t.reason), sessionId: nil) }
        }
    }
    public func security(_ id: Int) async throws -> SecurityWatch { try Self.decoder.decode(SecurityWatch.self, from: await call("monitors/\(id)/security")) }
    public func history(_ id: Int, hours: Int) async throws -> MonitorHistory {
        try Self.decoder.decode(MonitorHistory.self, from: await call("monitors/\(id)/history?hours=\(hours)&offset=\(TimeZone.current.secondsFromGMT())"))
    }

    private struct Made: Decodable { let id: Int; let token: String? }
    @discardableResult
    public func save(_ c: MonitorConfig, id: Int? = nil) async throws -> Int {
        defer { Task { try? await refresh() } }
        if let id { try await call("monitors/\(id)", "PUT", c); return id }
        return try Self.decoder.decode(Made.self, from: await call("monitors", "POST", c)).id
    }
    public func remove(_ m: Monitor) async throws {
        try await call("monitors/\(m.id)", "DELETE")
        if open == m.id { open = nil }
        list?.removeAll { $0.id == m.id }
    }
    public func check(_ id: Int) async throws {
        try await call("monitors/\(id)/check", "POST")
        try await Task.sleep(for: .milliseconds(900))
        try await refresh()
    }
    /// Puts the reporter on a server over SSH. `address` is the hub as the server reaches it.
    @discardableResult
    public func watch(host: String, address: String, security: Bool) async throws -> Int {
        try await refresh()
        let server = app.server(host)
        // What matters for security is mostly readable by the administrator only.
        if security, !server.isRoot { try await server.setRoot(true) }
        let old = monitor(host: host)
        var id = old?.id, token = old?.token
        if let old, (old.config.security ?? false) != security {
            var c = old.config
            c.security = security
            try await call("monitors/\(old.id)", "PUT", c)
        }
        if old == nil {
            var c = MonitorConfig(.server)
            (c.name, c.host, c.security) = (app.library.host(host)?.value.title ?? "Server", host, security)
            let made = try Self.decoder.decode(Made.self, from: await call("monitors", "POST", c))
            (id, token) = (made.id, made.token)
        }
        guard let id, let token else { throw HubProblem.failed("the hub gave no address for this server") }
        if security {
            // An older hub keeps the monitor but drops fields it does not know.
            try await refresh()
            guard monitor(host: host)?.config.security == true else {
                if old == nil { _ = try? await call("monitors/\(id)", "DELETE") }
                throw HubProblem.failed("your hub is older than this app and cannot watch a server's security yet. Update the hub first, or switch that off here")
            }
        }
        do {
            let base = address.trimmingCharacters(in: .init(charactersIn: "/ \n"))
            try await server.inspector.reportTo(url: "\(base)/api/agent/\(token)", security: security)
        } catch {
            if old == nil { _ = try? await call("monitors/\(id)", "DELETE") }
            throw error
        }
        try await refresh()
        return id
    }
    public func forget(host: String) async throws { try await app.server(host).inspector.reportTo(url: nil, security: false) }

    public func refreshChannels() async throws {
        struct Answer: Decodable { let channels: [Channel] }
        let asked = cookie
        let new = try Self.decoder.decode(Answer.self, from: try await call("channels")).channels
        if cookie == asked { channels = new }
    }
    @discardableResult
    public func save(_ c: Channel) async throws -> Int {
        var id = c.id
        if id == 0 { id = try Self.decoder.decode(Made.self, from: await call("channels", "POST", c)).id } else { try await call("channels/\(id)", "PUT", c) }
        try await refreshChannels()
        return id
    }
    public func remove(_ c: Channel) async throws {
        try await call("channels/\(c.id)", "DELETE")
        try await refreshChannels()
    }
    public func test(_ id: Int) async throws { try await call("channels/\(id)/test", "POST") }

    public struct StatusPage: Codable, Equatable, Sendable {
        public var on: Bool
        public var title, text: String
        public var monitors: [Int]
    }
    /// Nothing if only its own server reaches the hub.
    public var statusAddress: URL? { (publicAddress ?? (server == nil ? hub?.absoluteString : nil)).flatMap { URL(string: $0 + "/status") } }
    public func statusPage() async throws -> StatusPage { try Self.decoder.decode(StatusPage.self, from: await call("status")) }
    public func save(_ p: StatusPage) async throws { try await call("status", "PUT", p) }

    /// The Firebase project that a browser told the hub about, for this device to use as well.
    public func firebaseConfig() async -> String? {
        struct Project: Decodable { let projectId, apiKey: String }
        guard let d = try? await call("firebase"), let p = try? Self.decoder.decode(Project.self, from: d) else { return nil }
        return "apiKey: \"\(p.apiKey)\", projectId: \"\(p.projectId)\""
    }
}
extension WindowModel {
    public func monitorServer(_ host: String) {
        section = .monitor
        select(nil)
        if app.monitors.hub != nil { app.hubs.watch(host) }
    }
}
