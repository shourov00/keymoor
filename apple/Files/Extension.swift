import AppLogic
import FileProvider
import UniformTypeIdentifiers

/// The system starts one per shown host, as its own process. The server work is in `ServedFiles`.
final class Extension: NSObject, NSFileProviderReplicatedExtension {
    private let files: ServedFiles?
    private let manager: NSFileProviderManager?
    private let lookout: Lookout

    required init(domain: NSFileProviderDomain) {
        manager = NSFileProviderManager(for: domain)
        lookout = Lookout(manager)
        let host = domain.identifier.rawValue
        if let folder = ServedPlace.folder, let key = try? ServedPlace.key(create: false) {
            files = ServedFiles(host: host, vault: folder, key: key, ids: ServedPlace.ids(host))
        } else { files = nil }
        super.init()
    }
    func invalidate() { lookout.stop() }

    private func work(_ f: @escaping @Sendable (ServedFiles, Progress) async throws -> Void, failed: @escaping @Sendable (Error) -> Void) -> Progress {
        let progress = Progress(totalUnitCount: 1000)
        let files = files
        let task = Task {
            do {
                guard let files else { throw ServedProblem.login }
                try await f(files, progress)
                progress.completedUnitCount = 1000
            } catch { failed(translate(error)) }
        }
        progress.cancellationHandler = { task.cancel() }
        return progress
    }

    func item(for id: NSFileProviderItemIdentifier, request: NSFileProviderRequest, completionHandler done: @escaping (NSFileProviderItem?, Error?) -> Void) -> Progress {
        guard id != .trashContainer, id != .workingSet else {
            done(nil, NSError.fileProviderErrorForNonExistentItem(withIdentifier: id))
            return Progress()
        }
        return work { files, _ in done(Item(try await files.item(id.served)), nil) } failed: { done(nil, $0) }
    }

    func fetchContents(for id: NSFileProviderItemIdentifier, version: NSFileProviderItemVersion?, request: NSFileProviderRequest, completionHandler done: @escaping (URL?, NSFileProviderItem?, Error?) -> Void) -> Progress {
        let manager = manager
        return work { files, progress in
            guard let manager else { throw ServedProblem.login }
            let to = try manager.temporaryDirectoryURL().appending(path: UUID().uuidString)
            let i = try await files.fetch(id.served, to: to) { progress.completedUnitCount = Int64($0 * 999) }
            done(to, Item(i), nil)
        } failed: { done(nil, nil, $0) }
    }

    func createItem(basedOn new: NSFileProviderItem, fields: NSFileProviderItemFields, contents: URL?, options: NSFileProviderCreateItemOptions = [], request: NSFileProviderRequest, completionHandler done: @escaping (NSFileProviderItem?, NSFileProviderItemFields, Bool, Error?) -> Void) -> Progress {
        let (name, parent, type, exists) = (new.filename, new.parentItemIdentifier.served, new.contentType ?? .data, options.contains(.mayAlreadyExist))
        return work { files, progress in
            if type.conforms(to: .symbolicLink) || type.conforms(to: .aliasFile) { throw ServedProblem.failed("Links cannot be copied to a server here.") }
            let folder = type.conforms(to: .directory)
            let i = try await files.create(name, in: parent, folder: folder, file: contents, mayExist: exists) { progress.completedUnitCount = Int64($0 * 999) }
            // What was there already may have other content than the copy on this device.
            done(Item(i), [], exists && !folder, nil)
        } failed: { done(nil, [], false, $0) }
    }

    func modifyItem(_ item: NSFileProviderItem, baseVersion: NSFileProviderItemVersion, changedFields: NSFileProviderItemFields, contents: URL?, options: NSFileProviderModifyItemOptions = [], request: NSFileProviderRequest, completionHandler done: @escaping (NSFileProviderItem?, NSFileProviderItemFields, Bool, Error?) -> Void) -> Progress {
        let (id, name, parent, base) = (item.itemIdentifier.served, item.filename, item.parentItemIdentifier.served, String(decoding: baseVersion.contentVersion, as: UTF8.self))
        let manager = manager
        return work { files, progress in
            var i = try await files.item(id)
            var fetch = false
            if changedFields.contains(.filename) || changedFields.contains(.parentItemIdentifier) { i = try await files.move(id, to: parent, name: name) }
            if changedFields.contains(.contents), let contents {
                let r = try await files.replace(id, with: contents, base: base) { progress.completedUnitCount = Int64($0 * 999) }
                (i, fetch) = (r.item, r.keptBoth)
            }
            // Tags, dates and the like stay on this device; a server has no place for them.
            done(Item(i), [], fetch, nil)
            if fetch { try? await manager?.signalEnumerator(for: .workingSet) }
        } failed: { done(nil, [], false, $0) }
    }

    func deleteItem(identifier id: NSFileProviderItemIdentifier, baseVersion: NSFileProviderItemVersion, options: NSFileProviderDeleteItemOptions = [], request: NSFileProviderRequest, completionHandler done: @escaping (Error?) -> Void) -> Progress {
        work { files, _ in
            try await files.delete(id.served, withContents: options.contains(.recursive))
            done(nil)
        } failed: { done($0) }
    }

    func enumerator(for id: NSFileProviderItemIdentifier, request: NSFileProviderRequest) throws -> NSFileProviderEnumerator {
        guard let files else { throw translate(ServedProblem.login) }
        guard id != .trashContainer else { throw CocoaError(.featureUnsupported) }
        lookout.used()
        return Listing(files, folder: id == .workingSet ? nil : id.served)
    }
}

/// Servers do not announce changes, so the folders in use are looked at every minute while the system
/// keeps this program running.
private final class Lookout: @unchecked Sendable {
    private let manager: NSFileProviderManager?
    private let lock = NSLock()
    private var task: Task<Void, Never>?
    init(_ m: NSFileProviderManager?) { manager = m }
    func used() {
        lock.withLock {
            guard task == nil else { return }
            task = Task { [manager] in
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(60))
                    if !Task.isCancelled { try? await manager?.signalEnumerator(for: .workingSet) }
                }
            }
        }
    }
    func stop() { lock.withLock { task?.cancel(); task = nil } }
}

private final class Listing: NSObject, NSFileProviderEnumerator, @unchecked Sendable {
    private let files: ServedFiles, folder: String?
    private let lock = NSLock()
    private var tasks: [Task<Void, Never>] = []
    init(_ f: ServedFiles, folder: String?) { (files, self.folder) = (f, folder) }
    func invalidate() { lock.withLock { tasks.forEach { $0.cancel() }; tasks = [] } }
    private func run(_ f: @escaping @Sendable () async -> Void) { lock.withLock { tasks.append(Task { await f() }) } }

    func enumerateItems(for observer: NSFileProviderEnumerationObserver, startingAt page: NSFileProviderPage) {
        run { [files, folder] in
            do {
                if let folder { observer.didEnumerate(try await files.children(folder).map(Item.init)) }
                observer.finishEnumerating(upTo: nil)
            } catch { observer.finishEnumeratingWithError(translate(error)) }
        }
    }
    func enumerateChanges(for observer: NSFileProviderChangeObserver, from anchor: NSFileProviderSyncAnchor) {
        run { [files, folder] in
            do {
                let d = if let folder { try await files.changes(in: folder) } else { try await files.changes() }
                if !d.changed.isEmpty { observer.didUpdate(d.changed.map(Item.init)) }
                if !d.gone.isEmpty { observer.didDeleteItems(withIdentifiers: d.gone.map { .init($0) }) }
                observer.finishEnumeratingChanges(upTo: Self.now, moreComing: false)
            } catch { observer.finishEnumeratingWithError(translate(error)) }
        }
    }
    func currentSyncAnchor(completionHandler done: @escaping (NSFileProviderSyncAnchor?) -> Void) { done(Self.now) }
    /// What was seen last is remembered per folder, so the anchor only has to be new each time.
    private static var now: NSFileProviderSyncAnchor { .init(Data(String(Date().timeIntervalSince1970).utf8)) }
}

private final class Item: NSObject, NSFileProviderItem {
    private let i: ServedItem
    init(_ i: ServedItem) { self.i = i }
    var itemIdentifier: NSFileProviderItemIdentifier { i.id == ServedItem.root ? .rootContainer : .init(i.id) }
    var parentItemIdentifier: NSFileProviderItemIdentifier { i.parent == ServedItem.root ? .rootContainer : .init(i.parent) }
    var filename: String { i.id == ServedItem.root ? "root" : i.name }
    var contentType: UTType { i.isFolder ? .folder : UTType(filenameExtension: (i.name as NSString).pathExtension) ?? .data }
    var capabilities: NSFileProviderItemCapabilities {
        if i.id == ServedItem.root { return [.allowsReading, .allowsAddingSubItems, .allowsContentEnumerating] }
        let common: NSFileProviderItemCapabilities = [.allowsReading, .allowsWriting, .allowsRenaming, .allowsReparenting, .allowsDeleting]
        return i.isFolder ? common.union([.allowsAddingSubItems, .allowsContentEnumerating]) : common.union(.allowsEvicting)
    }
    var documentSize: NSNumber? { i.isFolder ? nil : NSNumber(value: i.size) }
    var contentModificationDate: Date? { i.modified.map { Date(timeIntervalSince1970: Double($0)) } }
    var itemVersion: NSFileProviderItemVersion { .init(contentVersion: Data(i.content.utf8), metadataVersion: Data(i.metadata.utf8)) }
}

private extension NSFileProviderItemIdentifier {
    var served: String { self == .rootContainer ? ServedItem.root : rawValue }
}

private func translate(_ e: Error) -> Error {
    switch e {
    case ServedProblem.offline: return NSFileProviderError(.serverUnreachable)
    case ServedProblem.login: return NSFileProviderError(.notAuthenticated)
    case ServedProblem.missing: return NSFileProviderError(.noSuchItem)
    case ServedProblem.notEmpty: return NSFileProviderError(.directoryNotEmpty)
    case ServedProblem.exists(let i): return NSError.fileProviderErrorForCollision(with: Item(i))
    // The system does not try these again until something changes, such as the file or the permissions.
    case ServedProblem.failed(let text): return NSError(domain: NSFileProviderErrorDomain, code: NSFileProviderError.cannotSynchronize.rawValue, userInfo: [NSLocalizedDescriptionKey: text])
    case is CancellationError: return CocoaError(.userCancelled)
    default: return e
    }
}
