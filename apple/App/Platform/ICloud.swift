import AppLogic
import CloudKit
import Foundation

/// Keeps the personal vault in step through the user's private iCloud database. Everything in it
/// is encrypted before it gets here; iCloud only sees random names and sealed bytes.
@MainActor
final class ICloud: CloudSync {
    private let container: CKContainer
    private var engine: VaultEngine?

    /// Fails without the iCloud entitlement, as in unsigned builds, where CloudKit would crash.
    init?(container id: String?) {
        guard let id, Self.isEntitled else { return nil }
        container = CKContainer(identifier: id)
    }
    private static var isEntitled: Bool {
        #if os(macOS)
        guard let task = SecTaskCreateFromSelf(nil) else { return false }
        return SecTaskCopyValueForEntitlement(task, "com.apple.developer.icloud-services" as CFString, nil) != nil
        #elseif targetEnvironment(simulator)
        // The scripts build for the simulator without signing, and iOS offers no way to ask.
        return false
        #else
        return !ProcessInfo.processInfo.arguments.contains("-demo")
        #endif
    }
    func isAvailable() async -> Bool { (try? await container.accountStatus()) == .available }
    func start(vault: String, core: Core, report: @escaping @MainActor (Result<Void, Error>) -> Void) {
        stop()
        let e = VaultEngine(container.privateCloudDatabase, vault: vault, core: core) { r in Task { @MainActor in report(r) } }
        engine = e
        Task { await e.start() }
    }
    func stop() {
        if let engine { Task { await engine.stop() } }
        engine = nil
    }
    func push() { if let engine { Task { await engine.push() } } }
    func syncNow() { if let engine { Task { await engine.syncNow() } } }
    func deleteEverything() async throws { _ = try await container.privateCloudDatabase.deleteRecordZone(withID: VaultEngine.zone) }
}

private actor VaultEngine: CKSyncEngineDelegate {
    static let zone = CKRecordZone.ID(zoneName: "Vault")
    private let database: CKDatabase
    private let vault: String
    private let core: Core
    private let report: @Sendable (Result<Void, Error>) -> Void
    private var engine: CKSyncEngine?
    private var outgoing: [String: OutRecord] = [:]

    init(_ d: CKDatabase, vault: String, core: Core, report: @escaping @Sendable (Result<Void, Error>) -> Void) {
        (database, self.vault, self.core, self.report) = (d, vault, core, report)
    }
    func start() async {
        let state = (try? core.syncCursor(vaultId: vault)).flatMap { try? JSONDecoder().decode(CKSyncEngine.State.Serialization.self, from: $0) }
        let e = CKSyncEngine(.init(database: database, stateSerialization: state, delegate: self))
        engine = e
        if state == nil { e.state.add(pendingDatabaseChanges: [.saveZone(CKRecordZone(zoneID: Self.zone))]) }
        await syncNow()
    }
    func stop() async {
        let e = engine
        engine = nil
        await e?.cancelOperations()
    }
    func push() {
        queue()
    }
    func syncNow() async {
        guard let engine else { return }
        do {
            try await engine.fetchChanges()
            queue()
            try await engine.sendChanges()
            finished()
        } catch { fail(error) }
    }
    /// Tells the engine what waits to be sent. It sends when it sees fit, usually within seconds.
    private func queue() {
        guard let engine else { return }
        do {
            let list = try core.pendingRecords(vaultId: vault, limit: 300)
            for r in list { outgoing[r.id] = r }
            engine.state.add(pendingRecordZoneChanges: list.map { r in
                let id = CKRecord.ID(recordName: r.id, zoneID: Self.zone)
                return r.blob == nil ? .deleteRecord(id) : .saveRecord(id)
            })
        } catch { report(.failure(error)) }
    }
    private func finished() { if (try? core.hasPendingRecords(vaultId: vault)) == false { report(.success(())) } }
    private func fail(_ e: Error) {
        guard engine != nil else { return }
        guard let c = e as? CKError else { return report(.failure(e)) }
        switch c.code {
        case .networkFailure, .networkUnavailable, .serviceUnavailable, .requestRateLimited, .zoneBusy: report(.failure(CoreError.Offline(message: "iCloud cannot be reached")))
        case .operationCancelled, .partialFailure: break // The single records were dealt with.
        case .quotaExceeded: report(.failure(CoreError.Failed(message: "your iCloud storage is full")))
        case .notAuthenticated: report(.failure(SyncProblem.noICloud))
        default: report(.failure(e))
        }
    }


    private func record(for id: CKRecord.ID) -> CKRecord? {
        guard let r = outgoing[id.recordName], let blob = r.blob else {
            engine?.state.remove(pendingRecordZoneChanges: [.saveRecord(id)])
            return nil
        }
        // The tag holds CloudKit's own fields, which say on which version our change is based.
        let record = r.tag.flatMap(Self.decode) ?? CKRecord(recordType: "Item", recordID: id)
        record["blob"] = blob as NSData
        return record
    }
    private static func decode(_ d: Data) -> CKRecord? {
        guard let c = try? NSKeyedUnarchiver(forReadingFrom: d) else { return nil }
        c.requiresSecureCoding = true
        return CKRecord(coder: c)
    }
    private static func encode(_ r: CKRecord) -> Data {
        let c = NSKeyedArchiver(requiringSecureCoding: true)
        r.encodeSystemFields(with: c)
        return c.encodedData
    }
    private func take(_ r: CKRecord) throws {
        guard let blob = r["blob"] as? Data else { return }
        _ = try core.applyRemote(vaultId: vault, id: r.recordID.recordName, blob: blob, tag: Self.encode(r))
    }
    func nextRecordZoneChangeBatch(_ context: CKSyncEngine.SendChangesContext, syncEngine: CKSyncEngine) async -> CKSyncEngine.RecordZoneChangeBatch? {
        let waiting = syncEngine.state.pendingRecordZoneChanges.filter { context.options.scope.contains($0) }
        return await CKSyncEngine.RecordZoneChangeBatch(pendingChanges: waiting) { await self.record(for: $0) }
    }

    func handleEvent(_ event: CKSyncEngine.Event, syncEngine: CKSyncEngine) async {
        guard engine === syncEngine || engine == nil else { return }
        do {
            switch event {
            case .stateUpdate(let e): try core.setSyncCursor(vaultId: vault, cursor: JSONEncoder().encode(e.stateSerialization))
            case .accountChange(let e):
                switch e.changeType {
                case .signIn: queue()
                case .signOut, .switchAccounts:
                    // Everything stays here; another account must not get it by itself.
                    try turnOff("The iCloud account of this device changed. Turn syncing on again to use the new one.")
                @unknown default: break
                }
            case .fetchedDatabaseChanges(let e):
                for d in e.deletions where d.zoneID == Self.zone {
                    if d.reason == .encryptedDataReset {
                        try core.resetSync(vaultId: vault)
                        syncEngine.state.add(pendingDatabaseChanges: [.saveZone(CKRecordZone(zoneID: Self.zone))])
                        queue()
                    } else {
                        try turnOff("Your data was deleted from iCloud, so syncing is off. Everything is still on this device.")
                    }
                }
            case .fetchedRecordZoneChanges(let e):
                for m in e.modifications { try take(m.record) }
                for d in e.deletions { try core.applyRemoteDeletion(vaultId: vault, id: d.recordID.recordName) }
            case .sentRecordZoneChanges(let e):
                for r in e.savedRecords {
                    let id = r.recordID.recordName
                    try core.markSent(vaultId: vault, id: id, revision: outgoing.removeValue(forKey: id)?.revision ?? 0, tag: Self.encode(r))
                }
                for id in e.deletedRecordIDs {
                    outgoing[id.recordName] = nil
                    try core.markSent(vaultId: vault, id: id.recordName, revision: 0, tag: nil)
                }
                for f in e.failedRecordSaves { try failed(f.record, f.error, syncEngine) }
                for (id, error) in e.failedRecordDeletes where error.code == .unknownItem || error.code == .zoneNotFound {
                    try core.markSent(vaultId: vault, id: id.recordName, revision: 0, tag: nil)
                }
                queue()
            case .didFetchChanges, .didSendChanges: finished()
            case .sentDatabaseChanges, .willFetchChanges, .willFetchRecordZoneChanges, .didFetchRecordZoneChanges, .willSendChanges: break
            @unknown default: break
            }
        } catch { report(.failure(error)) }
    }
    private func failed(_ r: CKRecord, _ error: CKError, _ e: CKSyncEngine) throws {
        let id = r.recordID.recordName
        switch error.code {
        case .serverRecordChanged:
            // Somebody was faster. The core merges field by field; the result is sent next.
            if let theirs = error.serverRecord { try take(theirs) }
        case .zoneNotFound:
            e.state.add(pendingDatabaseChanges: [.saveZone(CKRecordZone(zoneID: Self.zone))])
            try core.applyRemoteDeletion(vaultId: vault, id: id)
        case .unknownItem: try core.applyRemoteDeletion(vaultId: vault, id: id)
        case .quotaExceeded: fail(error)
        default: break // The engine tries again by itself.
        }
    }
    private func turnOff(_ why: String) throws {
        try core.resetSync(vaultId: vault)
        try core.setLocalPreference(name: "sync", value: "off")
        engine = nil
        report(.failure(CoreError.Failed(message: why)))
    }
}
