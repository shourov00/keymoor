import Foundation
import Observation

@MainActor @Observable
public final class SnippetRequest: Identifiable {
    public enum Target: Hashable, Sendable { case session, panes, tabs, hosts }
    public nonisolated let id = UUID()
    public let label: String
    public var script: String
    public let variables: [SnippetVariable]
    /// The command is written in the dialog instead of coming from a snippet.
    public let isFree: Bool
    public var values: [String: String]
    public var target: Target
    public var hosts: Set<String>
    /// Only typed, not run.
    public var pasteOnly: Bool

    init(_ s: Snippet, target: Target) {
        (label, script, pasteOnly, hosts, self.target) = (s.label, s.script, s.pasteOnly, Set(s.targetHostIds), target)
        variables = snippetVariables(script: s.script)
        isFree = s.script.isEmpty
        values = Dictionary(variables.map { ($0.name, $0.defaultValue) }) { a, _ in a }
    }
    public var command: String { isFree ? script : renderSnippet(script: script, values: variables.map { .init(name: $0.name, value: values[$0.name] ?? "") }) }
}

@MainActor @Observable
public final class HostRun: Identifiable {
    public enum Result: Equatable { case waiting, running, done(CommandOutput), failed(String) }
    public nonisolated let id = UUID()
    public let label: String
    public let command: String
    public let hosts: [HostEntry]
    public fileprivate(set) var results: [String: Result]
    @ObservationIgnored fileprivate var task: Task<Void, Never>?
    fileprivate init(_ label: String, _ command: String, _ hosts: [HostEntry]) {
        (self.label, self.command, self.hosts) = (label, command, hosts)
        results = Dictionary(uniqueKeysWithValues: hosts.map { ($0.id, .waiting) })
    }
    public var isRunning: Bool { results.values.contains { $0 == .waiting || $0 == .running } }
    public var failures: Int {
        results.values.filter {
            switch $0 {
            case .failed: true
            case .done(let o): o.code != 0
            default: false
            }
        }.count
    }
    public func cancel() { task?.cancel() }
}

extension AppModel {
    /// Runs at once if nothing has to be asked.
    public func start(snippet s: SnippetEntry, in w: WindowModel, target: SnippetRequest.Target? = nil) {
        let r = SnippetRequest(s.value, target: target ?? (w.session == nil || !s.value.targetHostIds.isEmpty && w.panel == nil ? .hosts : .session))
        if r.variables.isEmpty, r.target != .hosts || !r.hosts.isEmpty { run(r, in: w) } else { w.snippetRequest = r }
    }
    public func run(_ r: SnippetRequest, in w: WindowModel) {
        w.snippetRequest = nil
        let command = r.command
        let targets: [Session]
        switch r.target {
        case .hosts: return run(command, label: r.label, on: Array(r.hosts), in: w)
        case .session: targets = w.session.map { [$0] } ?? []
        case .panes: targets = w.terminalTab?.ordered ?? []
        case .tabs: targets = w.tabs.compactMap(\.terminal).flatMap(\.ordered)
        }
        for s in targets where !s.isWatched && s.state == .connected { s.insert(command, run: !r.pasteOnly) }
        w.focusTerminal()
    }
    public func request(hosts: Set<String>, snippet: Snippet? = nil) -> SnippetRequest {
        let r = SnippetRequest(snippet ?? blankSnippet(), target: .hosts)
        r.hosts = hosts
        return r
    }
    /// Without opening terminals, a few hosts at a time.
    public func run(_ command: String, label: String, on ids: [String], in w: WindowModel) {
        let hosts = library.hosts.filter { ids.contains($0.id) }
        guard !hosts.isEmpty else { return }
        let run = HostRun(label, command, hosts)
        w.hostRun = run
        let asker = ConnectionAsker(prompts)
        run.task = Task { [core] in
            await withTaskGroup(of: Void.self) { group in
                var next = hosts.makeIterator()
                @MainActor func one() {
                    guard let h = next.next() else { return }
                    group.addTask { @MainActor in
                        guard !Task.isCancelled else { return run.results[h.id] = .failed("Cancelled") }
                        run.results[h.id] = .running
                        do { run.results[h.id] = .done(try await core.runCommand(hostId: h.id, command: command, prompts: asker)) } catch {
                            run.results[h.id] = .failed(error.userText ?? "Cancelled")
                        }
                    }
                }
                for _ in 0..<8 { one() }
                while await group.next() != nil { one() }
            }
        }
    }
    public func install(key: String, on host: String) async throws { try await core.installKey(keyId: key, hostId: host, prompts: ConnectionAsker(prompts)) }
    public func delete(tag: String) {
        change([.host]) {
            for h in library.hosts where h.value.tags.contains(tag) && library.canEdit(h.vaultId) {
                var v = h.value
                v.tags.removeAll { $0 == tag }
                _ = try core.saveHost(vaultId: h.vaultId, id: h.id, value: v)
            }
        }
    }
}
extension Session {
    /// Puts a command at the prompt and, if wanted, runs it. Several lines arrive as one command.
    public func insert(_ command: String, run: Bool) {
        let text = command.trimmingCharacters(in: .newlines)
        if text.contains("\n") { sendPasted(text) } else { send(Data(text.utf8)) }
        if run { send(Data("\r".utf8)) }
    }
    private func sendPasted(_ text: String) {
        let lines = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\n", with: "\r")
        send(Data((surface?.bracketedPaste == true ? "\u{1b}[200~\(lines)\u{1b}[201~" : lines).utf8))
    }
}

@MainActor @Observable
public final class LogPlayer {
    public let log: SessionLogEntry
    @ObservationIgnored public let data: Data
    public private(set) var position = 0
    public var playing = false
    public var speed = 1.0
    @ObservationIgnored public var onReset: (() -> Void)?
    @ObservationIgnored public var onOutput: ((Data) -> Void)?
    /// Bytes per second. Only the output is recorded, not when it came, so it runs evenly, and long
    /// pauses are not repeated.
    @ObservationIgnored private let rate: Double

    public init(_ l: SessionLogEntry, data: Data) {
        log = l
        self.data = data
        rate = max(600, Double(data.count) / max(1, min(Double(l.value.endedAt - l.value.startedAt), 120)))
    }
    public var fraction: Double { data.isEmpty ? 1 : Double(position) / Double(data.count) }
    public var size: Int { data.count }
    public func advance(_ seconds: Double) {
        guard playing else { return }
        show(until: position + max(1, Int(seconds * rate * speed)))
        if position == data.count { playing = false }
    }
    public func seek(_ f: Double) {
        let target = Int(Double(data.count) * min(max(f, 0), 1))
        if target < position {
            onReset?()
            position = 0
        }
        show(until: target)
    }
    /// Shows the rest at once, in pieces, so that the app does not stand still meanwhile.
    public func showAll() async {
        while position < data.count, !playing {
            show(until: position + 256 << 10)
            await Task.yield()
        }
    }
    private func show(until end: Int) {
        let end = min(end, data.count)
        guard end > position else { return }
        onOutput?(data.subdata(in: position..<end))
        position = end
    }
}
