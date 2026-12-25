import AppLogic
import Foundation
import Network
import Observation

@MainActor @Observable
final class Nearby {
    struct Found: Identifiable, Hashable { let id: String; let name: String; let endpoint: NWEndpoint }
    private(set) var found: [Found] = []
    @ObservationIgnored private var browser: NWBrowser?

    func start() {
        guard browser == nil else { return }
        let b = NWBrowser(for: .bonjour(type: "_ssh._tcp", domain: nil), using: .tcp)
        b.browseResultsChangedHandler = { results, _ in
            let list = results.compactMap { r -> Found? in
                guard case .service(let name, _, let domain, _) = r.endpoint else { return nil }
                return Found(id: name + domain, name: name, endpoint: r.endpoint)
            }
            MainActor.assumeIsolated { self.found = list.sorted { $0.name < $1.name } }
        }
        b.start(queue: .main)
        browser = b
    }
    func stop() {
        browser?.cancel()
        (browser, found) = (nil, [])
    }
    /// The address and port behind a name, by connecting to it once.
    func resolve(_ f: Found) async -> (address: String, port: UInt16)? {
        let c = NWConnection(to: f.endpoint, using: .tcp)
        defer { c.cancel() }
        let ready = await withTaskGroup(of: Bool.self) { group in
            group.addTask {
                await withCheckedContinuation { done in
                    let once = Once()
                    c.stateUpdateHandler = { s in
                        switch s {
                        case .ready: if once.first() { done.resume(returning: true) }
                        case .failed, .cancelled: if once.first() { done.resume(returning: false) }
                        default: break
                        }
                    }
                    c.start(queue: .global())
                }
            }
            group.addTask {
                try? await Task.sleep(for: .seconds(4))
                c.cancel()
                return false
            }
            defer { group.cancelAll() }
            return await group.next() ?? false
        }
        guard ready, case .hostPort(let host, let port)? = c.currentPath?.remoteEndpoint else { return nil }
        // The name keeps working when the router hands out new addresses.
        let name = f.name.replacingOccurrences(of: " ", with: "-").filter { $0.isLetter || $0.isNumber || $0 == "-" }
        if name.allSatisfy(\.isASCII), !name.isEmpty, await Self.exists(name + ".local") { return (name + ".local", port.rawValue) }
        return ("\(host)".split(separator: "%").first.map(String.init) ?? "\(host)", port.rawValue)
    }
    private nonisolated static func exists(_ name: String) async -> Bool {
        await Task.detached {
            var out: UnsafeMutablePointer<addrinfo>?
            defer { if let out { freeaddrinfo(out) } }
            return getaddrinfo(name, nil, nil, &out) == 0
        }.value
    }
}
final class Once: @unchecked Sendable {
    private let lock = NSLock()
    private var used = false
    func first() -> Bool { lock.withLock { defer { used = true }; return !used } }
}
