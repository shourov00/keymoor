import CoreKit
import Foundation
import Observation

public enum FileSort: String, CaseIterable, Codable, Sendable { case name, size, modified, kind }

@MainActor @Observable
public final class FilePane: Identifiable {
    public nonisolated let id = UUID()
    @ObservationIgnored unowned let app: AppModel
    public private(set) var hostId: String?
    public private(set) var asRoot = false
    public private(set) var path = ""
    public private(set) var entries: [FileEntry] = []
    public private(set) var loading = false
    public private(set) var error: String?
    public private(set) var steps: [String] = []
    public var selection = Set<String>()
    public var filter = ""
    public var sort = FileSort.name
    public var ascending = true
    public private(set) var history: [String] = []
    /// Nobody said yet whose files this side shows.
    public internal(set) var asksWhose = false
    @ObservationIgnored public private(set) var remote: RemoteFiles?
    @ObservationIgnored private var task: Task<Void, Never>?

    init(app: AppModel, host: String?) {
        self.app = app
        hostId = host
    }
    public var isLocal: Bool { hostId == nil }
    public var isOpen: Bool { !asksWhose && (isLocal || remote != nil) }
    public var title: String { hostId.flatMap { app.library.host($0)?.value.title } ?? app.services.deviceName }

    public var shown: [FileEntry] {
        let list = entries.filter { (app.preferences.showHiddenFiles || !$0.name.hasPrefix(".")) && (filter.isEmpty || $0.name.localizedCaseInsensitiveContains(filter)) }
        return list.sorted { a, b in
            if a.isFolder != b.isFolder { return a.isFolder }
            let order: Bool? = switch sort {
            case .name: nil
            case .size: a.size == b.size ? nil : a.size < b.size
            case .modified: a.modified == b.modified ? nil : a.modified ?? 0 < b.modified ?? 0
            case .kind: ending(a) == ending(b) ? nil : ending(a) < ending(b)
            }
            let byName = a.name.localizedStandardCompare(b.name) == .orderedAscending
            return (order ?? byName) == ascending
        }
    }
    private func ending(_ e: FileEntry) -> String { (e.name as NSString).pathExtension.lowercased() }
    public var selected: [FileEntry] { shown.filter { selection.contains($0.path) } }
    public var parent: String? { path == "/" || path.isEmpty ? nil : (path as NSString).deletingLastPathComponent }

    public func switchTo(host: String?, asRoot: Bool = false) {
        task?.cancel()
        remote = nil
        asksWhose = false
        (hostId, self.asRoot, path, entries, history, error) = (host, asRoot, "", [], [], nil)
        open(nil)
    }
    /// Goes to a folder; without one, to where this side starts.
    public func open(_ folder: String?, remember: Bool = true) {
        task?.cancel()
        loading = true
        task = Task {
            defer { if !Task.isCancelled { loading = false } }
            do {
                if let hostId, remote == nil {
                    steps = []
                    let asker = ConnectionAsker(app.prompts, session: id) { [weak self] _, text in self?.steps.append(text) }
                    remote = try await app.core.openFiles(hostId: hostId, asRoot: asRoot, prompts: asker)
                }
                let target: String
                if let folder { target = folder } else if let remote {
                    let host = hostId.flatMap { app.library.host($0)?.value }
                    let start = host.flatMap { try? app.core.effectiveSettings(host: $0).settings.sftpPath } ?? ""
                    target = start.isEmpty ? remote.home() : try await remote.realPath(path: start)
                } else { target = app.localStart.path }
                let list = try await listing(target)
                guard !Task.isCancelled else { return }
                if remember, !path.isEmpty, path != target { history.append(path) }
                if path != target { selection = [] }
                (path, entries, error) = (target, list, nil)
                selection.formIntersection(Set(list.map(\.path)))
            } catch {
                guard !Task.isCancelled else { return }
                self.error = error.userText
                // A lost connection is made anew at the next attempt.
                if case CoreError.Offline = error { remote = nil }
            }
        }
    }
    private func listing(_ folder: String) async throws -> [FileEntry] {
        if let remote { return try await remote.list(path: folder) }
        return try await Task.detached { try LocalFiles.list(folder) }.value
    }
    public func reload() { open(path.isEmpty ? nil : path, remember: false) }
    public func goUp() { if let parent { open(parent) } }
    public func goBack() { if let last = history.popLast() { open(last, remember: false) } }
    public func activate(_ e: FileEntry) { if e.isFolder { open(e.path) } }
    func waitUntilLoaded() async { await task?.value }

    public func child(_ name: String) -> String { (path as NSString).appendingPathComponent(name) }

    public func change(_ work: @escaping (FilePane) async throws -> Void) {
        Task {
            do { try await work(self) } catch { app.report(error) }
            reload()
        }
    }
    public func makeFolder(_ name: String) {
        change { p in
            if let r = p.remote { try await r.makeDir(path: p.child(name)) } else { try FileManager.default.createDirectory(atPath: p.child(name), withIntermediateDirectories: false) }
        }
    }
    public func makeFile(_ name: String) {
        change { p in
            if let r = p.remote { try await r.createFile(path: p.child(name)) } else if !FileManager.default.createFile(atPath: p.child(name), contents: Data()) {
                throw CocoaError(.fileWriteUnknown)
            }
        }
    }
    public func rename(_ e: FileEntry, to name: String) {
        guard !name.isEmpty, name != e.name, !name.contains("/") else { return }
        change { p in
            if let r = p.remote {
                // Servers differ in whether a rename replaces a file. Never by accident.
                if try await r.exists(path: p.child(name)) { throw FileProblem.exists(name) }
                try await r.rename(from: e.path, to: p.child(name))
            } else { try FileManager.default.moveItem(atPath: e.path, toPath: p.child(name)) }
        }
    }
    public func delete(_ list: [FileEntry]) {
        change { p in
            for e in list {
                if let r = p.remote { try await r.delete(path: e.path) } else { try LocalFiles.trash(e.path) }
            }
        }
    }
    public func setMode(_ list: [FileEntry], _ mode: UInt32, recursive: Bool) {
        change { p in
            for e in list {
                if let r = p.remote {
                    if recursive, e.kind == .directory { try await r.setModeRecursive(path: e.path, mode: mode) } else { try await r.setMode(path: e.path, mode: mode) }
                } else { try FileManager.default.setAttributes([.posixPermissions: Int(mode)], ofItemAtPath: e.path) }
            }
        }
    }
    func place(_ path: String) -> Place? {
        if isLocal { return .local(path: path) }
        return remote.map { .remote(files: $0, path: path) }
    }
}

public enum FileProblem: LocalizedError {
    case exists(String), tooLarge, notText
    public var errorDescription: String? {
        switch self {
        case .exists(let n): "“\(n)” is already there."
        case .tooLarge: "This file is too large to edit here. Download it instead."
        case .notText: "This file is not text."
        }
    }
}

enum LocalFiles {
    static func list(_ folder: String) throws -> [FileEntry] {
        let fm = FileManager.default
        return try fm.contentsOfDirectory(atPath: folder).map { name in
            let path = (folder as NSString).appendingPathComponent(name)
            let a = (try? fm.attributesOfItem(atPath: path)) ?? [:]
            let type = a[.type] as? FileAttributeType
            var isFolder: ObjCBool = false
            let isLink = type == .typeSymbolicLink
            _ = fm.fileExists(atPath: path, isDirectory: &isFolder)
            return FileEntry(
                name: name, path: path, kind: isLink ? .symlink : type == .typeDirectory ? .directory : type == .typeRegular ? .file : .other,
                size: (a[.size] as? NSNumber)?.uint64Value ?? 0, modified: (a[.modificationDate] as? Date).map { UInt32(clamping: Int($0.timeIntervalSince1970)) },
                mode: (a[.posixPermissions] as? NSNumber)?.uint32Value, uid: nil, gid: nil, owner: a[.ownerAccountName] as? String, group: a[.groupOwnerAccountName] as? String,
                linkTarget: isLink ? try? fm.destinationOfSymbolicLink(atPath: path) : nil, linksToDirectory: isLink && isFolder.boolValue)
        }
    }
    static func trash(_ path: String) throws {
        #if os(macOS)
        try FileManager.default.trashItem(at: URL(fileURLWithPath: path), resultingItemURL: nil)
        #else
        try FileManager.default.removeItem(atPath: path)
        #endif
    }
}

@MainActor @Observable
public final class FilesTab: Identifiable {
    public nonisolated let id = UUID()
    public let left: FilePane
    public let right: FilePane
    public var activeRight = true
    init(app: AppModel, host: String?) {
        left = FilePane(app: app, host: nil)
        right = FilePane(app: app, host: host)
        left.open(nil)
        if host != nil { right.open(nil) } else { right.asksWhose = true }
    }
    public var active: FilePane { activeRight ? right : left }
    public var other: FilePane { activeRight ? left : right }
    public var title: String { right.isLocal ? "SFTP" : right.title }
    func close() {}
}

extension AppModel {
    public func filesTab(host: String?) -> FilesTab { FilesTab(app: self, host: host) }
}
@MainActor @Observable
public final class TransferItem: Identifiable {
    public enum State: Equatable { case waiting, running, paused, done, failed(String), cancelled }
    public nonisolated let id = UUID()
    public let name: String
    public let from: String
    public let to: String
    public internal(set) var state = State.waiting
    public internal(set) var progress: TransferProgress?
    public internal(set) var report: TransferReport?
    public internal(set) var question: ConflictInfo?
    @ObservationIgnored var answer: ((ConflictAnswer) -> Void)?
    @ObservationIgnored let source: Place
    @ObservationIgnored let target: Place
    @ObservationIgnored var transfer: Transfer?
    @ObservationIgnored var finished: ((TransferItem) -> Void)?
    /// Asked once and then used for the rest of the copy.
    @ObservationIgnored var conflict: Conflict = .ask

    init(name: String, from: String, to: String, source: Place, target: Place) {
        (self.name, self.from, self.to, self.source, self.target) = (name, from, to, source, target)
    }
    public var fraction: Double? { progress.flatMap { $0.bytesTotal > 0 ? Double($0.bytesDone) / Double($0.bytesTotal) : nil } }
    public var secondsLeft: Double? { progress.flatMap { $0.speed > 0 ? Double($0.bytesTotal - min($0.bytesDone, $0.bytesTotal)) / Double($0.speed) : nil } }
    public var isOver: Bool {
        switch state {
        case .done, .failed, .cancelled: true
        default: false
        }
    }
}

@MainActor @Observable
public final class TransferQueue {
    public private(set) var items: [TransferItem] = []
    @ObservationIgnored unowned let app: AppModel
    init(app: AppModel) { self.app = app }
    @ObservationIgnored public var onStart: (() -> Void)?
    /// Something is copied or waits for its turn; paused copies do not count.
    public var isBusy: Bool { items.contains { $0.state == .running || $0.state == .waiting } }

    public var active: [TransferItem] { items.filter { !$0.isOver } }
    public var fraction: Double? {
        let p = active.compactMap(\.progress)
        let total = p.reduce(0) { $0 + $1.bytesTotal }
        return total == 0 ? nil : Double(p.reduce(0) { $0 + $1.bytesDone }) / Double(total)
    }

    public func copy(_ entries: [FileEntry], from: FilePane, to: FilePane) { copy(entries, from: from, to: to, folder: to.path) }
    public func copy(_ entries: [FileEntry], from: FilePane, to: FilePane, folder: String) {
        for e in entries {
            let target = (folder as NSString).appendingPathComponent(e.name)
            guard let a = from.place(e.path), let b = to.place(target) else { continue }
            let item = TransferItem(name: e.name, from: "\(from.title):\(e.path)", to: "\(to.title):\(folder)", source: a, target: b)
            item.finished = { [weak to] _ in if to?.path == folder { to?.reload() } }
            add(item)
        }
    }
    public func upload(_ files: [URL], to: FilePane, folder: String? = nil) {
        for f in files {
            let folder = folder ?? to.path
            guard let b = to.place((folder as NSString).appendingPathComponent(f.lastPathComponent)) else { continue }
            let item = TransferItem(name: f.lastPathComponent, from: f.path, to: "\(to.title):\(folder)", source: .local(path: f.path), target: b)
            let opened = f.startAccess()
            item.finished = { [weak to] _ in
                if opened { f.stopAccess() }
                if to?.path == folder { to?.reload() }
            }
            add(item)
        }
    }
    @discardableResult
    public func download(_ e: FileEntry, from: FilePane, to file: URL) -> TransferItem? {
        guard let a = from.place(e.path) else { return nil }
        let item = TransferItem(name: e.name, from: "\(from.title):\(e.path)", to: file.path, source: a, target: .local(path: file.path))
        add(item)
        return item
    }
    func add(_ i: TransferItem) {
        let idle = !isBusy
        items.append(i)
        startNext()
        if idle { onStart?() }
    }
    private func startNext() {
        var running = items.filter { $0.state == .running }.count
        for i in items where i.state == .waiting {
            guard running < max(1, app.preferences.parallelTransfers) else { return }
            running += 1
            run(i)
        }
    }
    private func run(_ i: TransferItem) {
        let t = Transfer(from: i.source, to: i.target, conflict: i.conflict)
        (i.transfer, i.state) = (t, .running)
        Task {
            do {
                let r = try await t.run(events: TransferWatcher(i))
                i.report = r
                i.state = r.failed.isEmpty ? .done : .failed(r.failed.count == 1 ? "\(r.failed[0].path): \(r.failed[0].reason)" : "\(r.failed.count) files could not be copied")
            } catch {
                i.state = error.userText.map { .failed($0) } ?? .cancelled
            }
            i.transfer = nil
            i.question = nil
            i.finished?(i)
            startNext()
        }
    }
    public func pause(_ i: TransferItem) { if i.state == .running { i.transfer?.pause(); i.state = .paused } }
    public func resume(_ i: TransferItem) { if i.state == .paused { i.transfer?.resume(); i.state = .running } }
    public func cancel(_ i: TransferItem) {
        i.answer?(.init(choice: .skip, forAll: true))
        if let t = i.transfer { t.cancel() } else if i.state == .waiting { i.state = .cancelled }
    }
    /// Continues where it stopped: what is complete is recognised by size and time.
    public func retry(_ i: TransferItem) {
        guard i.isOver else { return }
        (i.state, i.progress, i.report, i.conflict) = (.waiting, nil, nil, .ifNewer)
        startNext()
    }
    public func answer(_ i: TransferItem, _ c: Conflict, forAll: Bool) {
        i.question = nil
        let f = i.answer
        i.answer = nil
        f?(.init(choice: c, forAll: forAll))
    }
    public func clearFinished() { items.removeAll(where: \.isOver) }
}
private final class TransferWatcher: TransferEvents, @unchecked Sendable {
    private weak var item: TransferItem?
    @MainActor init(_ i: TransferItem) { item = i }
    func progress(progress: TransferProgress) { DispatchQueue.main.async { MainActor.assumeIsolated { self.item?.progress = progress } } }
    func conflict(info: ConflictInfo) async -> ConflictAnswer {
        await withCheckedContinuation { c in
            Task { @MainActor in
                guard let i = self.item else { return c.resume(returning: .init(choice: .skip, forAll: true)) }
                i.answer = { c.resume(returning: $0) }
                i.question = info
            }
        }
    }
}
extension URL {
    func startAccess() -> Bool {
        #if canImport(Darwin)
        startAccessingSecurityScopedResource()
        #else
        false
        #endif
    }
    func stopAccess() {
        #if canImport(Darwin)
        stopAccessingSecurityScopedResource()
        #endif
    }
}

@MainActor @Observable
public final class RemoteEdit: Identifiable {
    public nonisolated let id = UUID()
    public let entry: FileEntry
    @ObservationIgnored let files: RemoteFiles
    public var text: String
    public private(set) var savedText: String
    public private(set) var saving = false
    private var modified: UInt32?
    public var isChanged: Bool { text != savedText }

    static let limit: UInt64 = 5 << 20
    public static func open(_ e: FileEntry, _ files: RemoteFiles) async throws -> RemoteEdit {
        guard e.size <= limit else { throw FileProblem.tooLarge }
        let data = try await files.readFile(path: e.path, limit: limit)
        guard !data.contains(0), let text = String(data: data, encoding: .utf8) else { throw FileProblem.notText }
        return RemoteEdit(e, files, text)
    }
    private init(_ e: FileEntry, _ f: RemoteFiles, _ t: String) { (entry, files, text, savedText, modified) = (e, f, t, t, e.modified) }

    /// Returns false if somebody else changed the file meanwhile; `force` overwrites their version.
    public func save(force: Bool = false) async throws -> Bool {
        saving = true
        defer { saving = false }
        if !force, let now = try? await files.stat(path: entry.path), now.modified != modified { return false }
        let content = text
        try await files.writeFile(path: entry.path, data: Data(content.utf8))
        savedText = content
        modified = try? await files.stat(path: entry.path).modified
        return true
    }
}
