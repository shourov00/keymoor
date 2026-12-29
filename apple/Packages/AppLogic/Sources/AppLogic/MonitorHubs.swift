import Foundation
import Observation

/// A hub that is reached through SSH can only measure its own server, so watching several servers takes several hubs.
@MainActor @Observable
public final class MonitorHubs {
    public private(set) var all: [Monitors] = []
    public private(set) var current: Monitors {
        didSet {
            guard oldValue !== current else { return }
            oldValue.open = nil
            current.takeLookers(of: oldValue)
        }
    }
    /// This device says so itself when something goes down, while the app runs.
    public var notifies: Bool { didSet { try? app.core.setLocalPreference(name: "hub-notify", value: notifies ? "on" : "off") } }
    @ObservationIgnored private unowned let app: AppModel
    @ObservationIgnored private var adding: String?
    @ObservationIgnored private weak var previous: Monitors?
    private static let preference = "hubs"

    init(app: AppModel) {
        self.app = app
        notifies = (try? app.core.localPreference(name: "hub-notify")) != "off"
        let ids = ((try? app.core.localPreference(name: Self.preference)) ?? "").split(separator: " ").map(String.init)
        let first = Monitors(app: app)
        let known = ([first] + ids.map { Monitors(app: app, id: $0) }).filter { $0.hub != nil }
        current = known.first ?? first
        all = known.isEmpty ? [first] : known
    }
    public var connected: [Monitors] { all.filter { $0.hub != nil } }
    public var down: Int { all.reduce(0) { $0 + $1.down } }
    func start() { all.forEach { $0.start() } }
    func pause() { all.forEach { $0.pause() } }

    public func find(host: String) -> (hub: Monitors, monitor: Monitor)? {
        for h in all { if let m = h.monitor(host: host) { return (h, m) } }
        return nil
    }
    public func choose(_ m: Monitors) { if all.contains(where: { $0 === m }) { current = m } }

    /// Shows the monitor of a server, or sets one up: on a hub that the server reaches, otherwise on a hub of its own.
    public func watch(_ host: String) {
        if let f = find(host: host) {
            choose(f.hub)
            f.hub.open = f.monitor.id
        } else if let m = ([current] + connected).first(where: { $0.address(from: host) != nil }) {
            choose(m)
            m.settingUp = host
        } else { add(host) }
    }
    /// Offers to install the hub on a server, beside those that are there.
    public func add(_ host: String) {
        if let m = all.first(where: { $0.server == host }) { return choose(m) }
        let m = current.hub == nil ? current : Monitors(app: app, id: String(UUID().uuidString.prefix(8)).lowercased())
        if m !== current {
            previous = current
            all.append(m)
            current = m
        }
        adding = host
        m.installing = host
    }
    /// After the installation was finished or cancelled.
    public func endAdding() {
        guard let host = adding else { return }
        adding = nil
        if current.hub == nil { drop(current) } else if current.server == host, current.monitor(host: host) == nil { current.settingUp = host }
    }

    func save() { try? app.core.setLocalPreference(name: Self.preference, value: connected.map(\.id).filter { !$0.isEmpty }.joined(separator: " ")) }
    func left(_ m: Monitors) {
        save()
        drop(m)
    }
    private func drop(_ m: Monitors) {
        // One always stays, to connect with.
        guard all.count > 1, all.contains(where: { $0 === m }) else { return }
        all.removeAll { $0 === m }
        if current === m { current = previous.flatMap { p in all.first { $0 === p } } ?? all[0] }
    }
}
