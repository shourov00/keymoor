import Foundation
import Observation

/// Machines that call one of the user's servers and are reached through it. The server knows which of them are there.
@MainActor @Observable
public final class Machines {
    public struct Way: Sendable {
        public var list: LinkedMachines?
        public var problem: String
        public init(list: LinkedMachines? = nil, problem: String = "") { (self.list, self.problem) = (list, problem) }
    }
    public private(set) var servers: [String] = []
    public private(set) var hosts: [MachineHost] = []
    public private(set) var ways: [String: Way] = [:]
    @ObservationIgnored unowned let app: AppModel
    @ObservationIgnored private var inspectors: [String: Inspector] = [:]
    @ObservationIgnored private var watching: Task<Void, Never>?
    @ObservationIgnored private var busy = false
    init(app: AppModel) { self.app = app }

    public var online: Int { ways.values.reduce(0) { $0 + ($1.list?.machines.filter(\.online).count ?? 0) } }
    public func host(_ server: String, _ m: LinkedMachine) -> String? { hosts.first { $0.serverId == server && $0.port == m.port }?.hostId }

    public func look() {
        guard watching == nil else { return }
        watching = Task { [weak self] in
            var again = true
            while !Task.isCancelled {
                await self?.refresh(again: again)
                again = false
                try? await Task.sleep(for: .seconds(6))
            }
        }
    }
    public func rest() {
        watching?.cancel()
        watching = nil
        if !busy { inspectors = [:] }
    }
    /// `again` also asks servers that did not answer: trying those every few seconds could lock the user out.
    public func refresh(again: Bool = true) async {
        #if DEBUG
        if isPretend { return }
        #endif
        hosts = (try? app.core.machineHosts()) ?? []
        servers = (hosts.map(\.serverId) + chosen).reduce(into: []) { if !$0.contains($1), app.library.host($1) != nil { $0.append($1) } }
        for s in servers where again || ways[s]?.problem.isEmpty != false { await refresh(s) }
    }
    #if DEBUG
    private var isPretend = false
    /// For pictures, without a server.
    public func pretend(_ list: LinkedMachines, through server: String, hosts known: [MachineHost]) { (isPretend, servers, hosts, ways) = (true, [server], known, [server: .init(list: list)]) }
    #endif
    public func refresh(_ server: String) async {
        do { ways[server] = .init(list: try await inspector(server).machines()) } catch {
            if Task.isCancelled { return }
            ways[server] = .init(list: ways[server]?.list, problem: error.localizedDescription)
            inspectors[server] = nil
        }
    }

    public func link(_ machine: String, through server: String) async throws -> String {
        try await changing(server) {
            let id = try await $0.linkMachine(machine: app.core.inspect(hostId: machine, prompts: ConnectionAsker(app.prompts)))
            chosen = chosen.filter { $0 != server } + [server]
            return id
        }
    }
    public func invite(_ server: String) async throws -> MachineInvitation {
        try await changing(server) { i in
            chosen = chosen.filter { $0 != server } + [server]
            return try await i.inviteMachine()
        }
    }
    public func endInvitation(_ id: String, _ server: String) async throws { try await changing(server) { try await $0.endInvitation(id: id) } }
    public func approve(_ a: AskingMachine, _ server: String) async throws { _ = try await changing(server) { try await $0.approveMachine(asking: a) } }
    public func save(_ m: LinkedMachine, _ server: String) async throws -> String { try await changing(server) { try $0.saveMachine(machine: m) } }
    public func drop(_ m: LinkedMachine, _ server: String) async throws { try await changing(server) { try await $0.dropMachine(machine: m) } }
    public func close(_ server: String) async throws {
        try await changing(server) { i in
            for m in try await i.machines().machines { try await i.dropMachine(machine: m) }
            try await i.closeMachines()
            chosen = chosen.filter { $0 != server }
        }
    }

    private func inspector(_ host: String) -> Inspector {
        if let i = inspectors[host] { return i }
        let i = app.core.inspect(hostId: host, prompts: ConnectionAsker(app.prompts))
        inspectors[host] = i
        return i
    }
    private func changing<T>(_ server: String, _ work: (Inspector) async throws -> T) async throws -> T {
        busy = true
        defer { busy = false }
        let r: Result<T, Error>
        do { r = .success(try await work(inspector(server))) } catch { r = .failure(error) }
        app.library.refresh([.host, .knownHost])
        await refresh()
        return try r.get()
    }
    /// Without machines nothing in the vault tells that a server was set up.
    private var chosen: [String] {
        get { ((try? app.core.localPreference(name: "machine-servers")) ?? nil).map { $0.split(separator: " ").map(String.init) } ?? [] }
        set { try? app.core.setLocalPreference(name: "machine-servers", value: newValue.joined(separator: " ")) }
    }
}
