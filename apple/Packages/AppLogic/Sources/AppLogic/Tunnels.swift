import Foundation
import Observation

@MainActor @Observable
public final class Tunnels {
    public struct Running {
        public internal(set) var state: ForwardState
        let tunnel: PortTunnel
        let run: UUID
        public var stats: ForwardStats { tunnel.stats() }
    }
    public private(set) var running: [String: Running] = [:]
    @ObservationIgnored unowned let app: AppModel
    init(app: AppModel) { self.app = app }

    public var active: Int { running.values.filter { if case .active = $0.state { true } else { false } }.count }

    public func start(_ rule: String) {
        guard running[rule] == nil else { return }
        app.attempt {
            let run = UUID()
            let t = try app.core.startTunnel(ruleId: rule, prompts: ConnectionAsker(app.prompts), events: TunnelWatcher(self, rule, run))
            running[rule] = .init(state: t.state(), tunnel: t, run: run)
        }
    }
    public func stop(_ rule: String) { running.removeValue(forKey: rule)?.tunnel.stop() }
    public func toggle(_ rule: String) { running[rule] == nil ? start(rule) : stop(rule) }
    func startAutomatic() { app.library.rules.filter(\.value.autoStart).forEach { start($0.id) } }
    func wake() { running.values.forEach { $0.tunnel.check() } }
    /// A rule that was changed runs with its new settings; a deleted one stops.
    func rulesChanged(_ old: [PortRuleEntry]) {
        for id in running.keys {
            guard let now = app.library.rules.first(where: { $0.id == id }) else { stop(id); continue }
            if let before = old.first(where: { $0.id == id }), before.value != now.value {
                stop(id)
                start(id)
            }
        }
    }
    fileprivate func changed(_ rule: String, _ s: ForwardState, _ run: UUID) {
        // Not the late news of a tunnel that was replaced.
        guard running[rule]?.run == run else { return }
        if case .stopped(let reason) = s {
            running[rule] = nil
            if let reason { app.report("\(app.library.rules.first { $0.id == rule }?.value.label ?? "Port forwarding"): \(reason)") }
        } else { running[rule]?.state = s }
    }
}
private final class TunnelWatcher: TunnelEvents, @unchecked Sendable {
    private weak var tunnels: Tunnels?
    private let rule: String
    private let run: UUID
    init(_ t: Tunnels, _ rule: String, _ run: UUID) { (tunnels, self.rule, self.run) = (t, rule, run) }
    func state(state: ForwardState) { DispatchQueue.main.async { MainActor.assumeIsolated { self.tunnels?.changed(self.rule, state, self.run) } } }
}
