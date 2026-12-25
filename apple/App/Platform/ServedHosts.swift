import AppLogic
import FileProvider
import Observation
import SwiftUI

@MainActor @Observable
final class ServedHosts {
    private static let shared = ServedHosts()
    private var ids = UserDefaults.standard.stringArray(forKey: "served") ?? [] {
        didSet { UserDefaults.standard.set(ids, forKey: "served") }
    }
    @ObservationIgnored private var written: ServedVault.Contents?
    @ObservationIgnored private var titles: [String: String] = [:]
    @ObservationIgnored private var timer: Timer?

    #if os(macOS)
    static let place = "the Finder"
    #else
    static let place = "the Files App"
    #endif
    #if DOWNLOAD
    // Its part of the Finder needs a developer's signature.
    static let isPossible = false
    #else
    static var isPossible: Bool { !isDemo }
    #endif
    static func contains(_ id: String) -> Bool { shared.ids.contains(id) }
    static func allows(_ id: String, _ app: AppModel) -> Bool {
        do {
            guard let o = try ServedVault.obstacle(id, app.core) else { return true }
            app.report(o)
        } catch { app.report(error) }
        return false
    }
    static func add(_ id: String, _ app: AppModel) {
        shared.ids.append(id)
        update(app)
        #if os(iOS)
        if let t = shared.titles[id] { app.report("“\(t)” is in the Files app now, under Locations.") }
        #endif
    }
    static func remove(_ id: String, _ app: AppModel) {
        shared.ids.removeAll { $0 == id }
        shared.take(id, app)
        update(app)
    }

    static func update(_ app: AppModel) {
        guard isPossible, !shared.ids.isEmpty || shared.written != nil else { return }
        shared.update(app)
    }
    private func update(_ app: AppModel) {
        do {
            for id in ids where try app.core.host(id: id) == nil {
                ids.removeAll { $0 == id }
                take(id, app)
            }
            guard let folder = ServedPlace.folder else { throw CocoaError(.fileNoSuchFile) }
            if ids.isEmpty {
                ServedVault.remove(folder)
                (written, titles) = (nil, [:])
                return
            }
            let now = try ServedVault.contents(ids, from: app.core)
            guard now != written, let key = try ServedPlace.key(create: true) else { return }
            try ServedVault.write(now, to: folder, key: key)
            written = now
            for id in ids {
                let (title, d) = (app.library.host(id)?.value.title ?? "Server", domain(id, app))
                let isNew = titles.updateValue(title, forKey: id) != title
                Task {
                    do {
                        if isNew { try await NSFileProviderManager.add(d) }
                        // A changed password may be the answer to an earlier refusal.
                        try await NSFileProviderManager(for: d)?.signalErrorResolved(NSFileProviderError(.notAuthenticated))
                    } catch { if isNew { app.report(error) } }
                }
            }
        } catch { app.report(error) }
    }
    private func domain(_ id: String, _ app: AppModel) -> NSFileProviderDomain {
        .init(identifier: .init(id), displayName: app.library.host(id)?.value.title ?? titles[id] ?? "Server")
    }
    private func take(_ id: String, _ app: AppModel) {
        let d = domain(id, app)
        titles[id] = nil
        Task {
            do {
                #if os(macOS)
                // Files that did not reach the server yet are kept.
                _ = try await NSFileProviderManager.remove(d, mode: .preserveDirtyUserData)
                #else
                try await NSFileProviderManager.remove(d)
                #endif
                if let f = ServedPlace.ids(id) { try? FileManager.default.removeItem(at: f) }
            } catch { app.report(error) }
        }
    }

    /// Asks the system to look for changes on the servers; on the Mac once a minute as well.
    static func look() {
        for id in shared.ids where isPossible {
            Task { try? await NSFileProviderManager(for: .init(identifier: .init(id), displayName: ""))?.signalEnumerator(for: .workingSet) }
        }
        #if os(macOS)
        guard shared.timer == nil else { return }
        shared.timer = .scheduledTimer(withTimeInterval: 60, repeats: true) { _ in MainActor.assumeIsolated { look() } }
        #endif
    }
}
