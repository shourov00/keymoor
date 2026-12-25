import CoreKit
import Foundation

// The system runs the File Provider as its own program, so this works and is tested without the app.

/// A second, small vault with only the hosts the user chose to show there. The program that serves
/// them can read nothing else.
public enum ServedVault {
    private static let current = "current"
    /// Hosts whose login would need an answer, or a key that cannot leave this app.
    public static func obstacle(_ host: String, _ core: Core) throws -> String? {
        var seen = Set<String>()
        return try all([host], core, &seen).lazy.compactMap { h -> String? in
            let s = h.value.settings, name = h.value.title
            switch s.protocol ?? .ssh { case .telnet, .serial: return "\(name) has no files: it is not reached with SSH."; default: break }
            let identity = try? s.identityId.flatMap { try core.identity(id: $0) }?.value
            let key = try? (s.keyId ?? identity?.keyId).flatMap { try core.key(id: $0) }?.value
            if let key, key.storage != .vault { return "\(name) uses a key that only this app can use." }
            guard key != nil || (s.password ?? identity?.password)?.isEmpty == false else { return "Save a password or a key for \(name) first. Nobody can answer questions there." }
            return nil
        }.first
    }
    private static func all(_ ids: [String], _ core: Core, _ seen: inout Set<String>) throws -> [HostEntry] {
        var out: [HostEntry] = []
        for id in ids where seen.insert(id).inserted {
            guard var h = try core.host(id: id) else { continue }
            var s = try core.effectiveSettings(host: h.value).settings
            if let own = try core.ownLogin(hostId: id) { (s.username, s.password, s.keyId, s.identityId) = (own.username, own.password, own.keyId, own.identityId) }
            (s.themeId, s.startupSnippetId, s.startupCommand, s.agentKeyIds, s.agentForwarding, s.detectOs, s.recordSessions) = (nil, nil, nil, nil, false, false, false)
            (h.value.settings, h.value.groupId, h.value.notes, h.value.tags) = (s, nil, "", [])
            out.append(h)
            out += try all(s.jumpHostIds ?? [], core, &seen)
        }
        return out
    }
    public struct Contents: Equatable {
        var hosts: [HostEntry] = [], identities: [IdentityEntry] = [], keys: [KeyEntry] = [], known: [KnownHostEntry] = []
    }
    public static func contents(_ hosts: [String], from core: Core) throws -> Contents {
        var out = Contents(), seen = Set<String>(), identities = Set<String>(), keys = Set<String>()
        out.hosts = try all(hosts, core, &seen)
        for h in out.hosts {
            if let k = h.value.settings.keyId { keys.insert(k) }
            if let i = h.value.settings.identityId, identities.insert(i).inserted, let e = try core.identity(id: i) {
                out.identities.append(e)
                if let k = e.value.keyId { keys.insert(k) }
            }
        }
        out.keys = try keys.sorted().compactMap { try core.key(id: $0) }.filter { $0.value.storage == .vault }
        out.known = try core.knownHosts(vaultId: nil)
        return out
    }
    /// Replaces the vault in `folder`. A program that has the old one open notices at its next use.
    public static func write(_ c: Contents, to folder: URL, key: Data) throws {
        let files = FileManager.default
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
        let name = UUID().uuidString + ".db"
        do {
            let new = try Core.open(path: folder.appendingPathComponent(name).path, key: key, platform: PlatformBridge(keys: NobodyThere()))
            for e in c.hosts { _ = try new.saveHost(vaultId: personal, id: e.id, value: e.value) }
            for e in c.identities { _ = try new.saveIdentity(vaultId: personal, id: e.id, value: e.value) }
            for e in c.keys { _ = try new.saveKey(vaultId: personal, id: e.id, value: e.value) }
            for e in c.known { _ = try new.saveKnownHost(vaultId: personal, id: e.id, value: e.value) }
        }
        try Data(name.utf8).write(to: folder.appendingPathComponent(current), options: .atomic)
        for f in try files.contentsOfDirectory(atPath: folder.path) where f.contains(".db") && !f.hasPrefix(name) { try? files.removeItem(at: folder.appendingPathComponent(f)) }
    }
    public static func remove(_ folder: URL) { try? FileManager.default.removeItem(at: folder) }
    /// Changes whenever the vault is written.
    public static func version(_ folder: URL) -> String? { (try? Data(contentsOf: folder.appendingPathComponent(current))).map { String(decoding: $0, as: UTF8.self) } }
    public static func open(_ folder: URL, key: Data) throws -> Core {
        guard let name = version(folder), !name.contains("/") else { throw ServedProblem.login }
        return try Core.open(path: folder.appendingPathComponent(name).path, key: key, platform: PlatformBridge(keys: NobodyThere()))
    }
}

private struct NobodyThere: DeviceKeys {
    func signWithEnclave(tag: String, reason: String, data: Data) async throws -> Data { throw PlatformError.Cancelled }
    func signWithSecurityKey(_ request: SecurityKeyRequest) async throws -> SecurityKeySignature { throw PlatformError.Cancelled }
}
/// Nobody is there to ask, so an unknown host key is refused and a missing password stays missing.
private final class NoAnswers: ConnectionPrompts, @unchecked Sendable {
    func verifyHostKey(info: HostKeyInfo) async -> Bool { false }
    func username(host: String) async -> String? { nil }
    func password(user: String, host: String, failed: Bool) async -> Secret? { nil }
    func keyPassphrase(key: String, failed: Bool) async -> Secret? { nil }
    func keyboardInteractive(name: String, instructions: String, prompts: [KeyboardPrompt]) async -> [String]? { nil }
    func banner(text: String) {}
    func step(kind: StepKind, text: String) {}
}

public enum ServedProblem: Error {
    case offline, missing, notEmpty
    /// The app has to be opened: the login changed, or the server has another key.
    case login
    case exists(ServedItem)
    case failed(String)
}

public struct ServedItem: Equatable, Sendable {
    public static let root = "root"
    public var id: String
    public var parent: String
    public var name: String
    public var isFolder: Bool
    public var size: UInt64
    public var modified: UInt32?
    public var mode: UInt32?
    public var content: String { isFolder ? "folder" : "\(modified ?? 0)-\(size)" }
    /// Changes when anything else does. Short, because the system allows 128 bytes.
    public var metadata: String {
        let text = "\(parent)/\(name)-\(mode ?? 0)-\(modified ?? 0)"
        return String(text.utf8.reduce(0xcbf2_9ce4_8422_2325 as UInt64) { ($0 ^ UInt64($1)) &* 0x100_0000_01b3 }, radix: 16)
    }
    fileprivate var stamp: String { content + " " + metadata }
}

/// Lasting names for files. A server only knows paths, but the system wants a file to stay the same
/// one after it was renamed.
final class ServedIds {
    private struct Node: Codable { var parent: String; var name: String; var stamp: String }
    private struct Stored: Codable { var nodes: [String: Node]; var listed: [String] }
    private var nodes: [String: Node] = [:]
    private var inside: [String: [String: String]] = [:]
    private(set) var listed: [String] = []
    private let file: URL?

    init(file: URL?) {
        self.file = file
        guard let file, let d = try? Data(contentsOf: file), let s = try? PropertyListDecoder().decode(Stored.self, from: d) else { return }
        (nodes, listed) = (s.nodes, s.listed)
        for (id, n) in nodes { inside[n.parent, default: [:]][n.name] = id }
    }
    func save() {
        guard let file else { return }
        let e = PropertyListEncoder()
        e.outputFormat = .binary
        try? e.encode(Stored(nodes: nodes, listed: listed)).write(to: file, options: .atomic)
    }
    func path(_ id: String) -> [String]? {
        var (out, at, steps) = ([String](), id, 0)
        while at != ServedItem.root {
            guard let n = nodes[at], steps < 200 else { return nil }
            out.append(n.name)
            (at, steps) = (n.parent, steps + 1)
        }
        return out.reversed()
    }
    func parent(_ id: String) -> String? { nodes[id]?.parent }
    func id(_ name: String, in parent: String) -> String {
        if let i = inside[parent]?[name] { return i }
        let i = UUID().uuidString
        nodes[i] = Node(parent: parent, name: name, stamp: "")
        inside[parent, default: [:]][name] = i
        return i
    }
    func note(_ i: ServedItem) { nodes[i.id]?.stamp = i.stamp }
    func move(_ id: String, to parent: String, name: String) {
        guard let old = nodes[id] else { return }
        inside[old.parent]?[old.name] = nil
        if let there = inside[parent]?[name] { remove(there) }
        nodes[id] = Node(parent: parent, name: name, stamp: old.stamp)
        inside[parent, default: [:]][name] = id
    }
    func remove(_ id: String) {
        guard let n = nodes.removeValue(forKey: id) else { return }
        inside[n.parent]?[n.name] = nil
        listed.removeAll { $0 == id }
        for c in inside.removeValue(forKey: id)?.values.map({ $0 }) ?? [] { remove(c) }
    }
    func compare(_ folder: String, with now: [ServedItem]) -> (changed: [ServedItem], gone: [String]) {
        let changed = now.filter { nodes[$0.id]?.stamp != $0.stamp }, there = Set(now.map(\.id))
        let gone = (inside[folder] ?? [:]).values.filter { !there.contains($0) }
        now.forEach(note)
        gone.forEach(remove)
        listed.removeAll { $0 == folder }
        listed.append(folder)
        if listed.count > 60 { listed.removeFirst(listed.count - 60) }
        return (changed, Array(gone))
    }
}

public actor ServedFiles {
    private let host: String, vault: URL, key: Data
    private let ids: ServedIds
    private var core: Core?, version: String?
    private var remote: RemoteFiles?, start = ""
    private var opening: Task<(RemoteFiles, String), Error>?

    /// `ids` is a file that must last as long as the host is shown.
    public init(host: String, vault: URL, key: Data, ids: URL?) {
        (self.host, self.vault, self.key) = (host, vault, key)
        self.ids = ServedIds(file: ids)
    }

    private func connect() async throws -> RemoteFiles {
        // Another password or address: the app wrote a new vault.
        if let v = ServedVault.version(vault), v != version { (core, remote, opening, version) = (nil, nil, nil, v) }
        if let remote { return remote }
        let core = try self.core ?? ServedVault.open(vault, key: key)
        self.core = core
        let host = host
        let task = opening ?? Task {
            let r = try await core.openFiles(hostId: host, asRoot: false, prompts: NoAnswers())
            let wanted = try core.host(id: host)?.value.settings.sftpPath ?? ""
            return (r, wanted.isEmpty ? r.home() : try await r.realPath(path: wanted))
        }
        opening = task
        defer { opening = nil }
        let (r, s) = try await task.value
        (remote, start) = (r, s)
        return r
    }
    /// Does something with the server; if the connection had died, once more with a new one.
    private func with<T>(_ work: (RemoteFiles) async throws -> T) async throws -> T {
        let fresh = remote == nil
        do { return try await work(connected()) } catch CoreError.Offline where !fresh {
            remote = nil
            do { return try await work(connected()) } catch { throw problem(error) }
        } catch { throw problem(error) }
    }
    private func connected() async throws -> RemoteFiles {
        // Without anybody to answer, a missing password counts as cancelled.
        do { return try await connect() } catch CoreError.Cancelled { throw ServedProblem.login }
    }
    private func problem(_ e: Error) -> Error {
        switch e {
        case CoreError.Offline: remote = nil; return ServedProblem.offline
        case CoreError.Login: return ServedProblem.login
        case CoreError.Cancelled: return CancellationError()
        case let e as CoreError: return ServedProblem.failed(e.userText ?? "Stopped")
        default: return e
        }
    }
    private func path(_ id: String) throws -> String {
        guard let p = ids.path(id) else { throw ServedProblem.missing }
        return p.reduce(start) { $0 == "/" ? "/" + $1 : $0 + "/" + $1 }
    }
    private func item(_ e: FileEntry, name: String, in parent: String) -> ServedItem {
        .init(id: ids.id(name, in: parent), parent: parent, name: name, isFolder: e.kind == .directory, size: e.size, modified: e.modified, mode: e.mode)
    }

    public func item(_ id: String) async throws -> ServedItem {
        if id == ServedItem.root { return .init(id: id, parent: id, name: "", isFolder: true, size: 0, modified: nil, mode: nil) }
        return try await with { r in
            let p = try path(id)
            do {
                let e = try await r.stat(path: p)
                return item(e, name: ids.path(id)!.last!, in: ids.parent(id)!)
            } catch let CoreError.Failed(m) {
                if try await r.exists(path: p) { throw CoreError.Failed(message: m) }
                throw ServedProblem.missing
            }
        }
    }
    private func read(_ folder: String) async throws -> [ServedItem] {
        try await with { r in
            let p = try path(folder)
            var out: [ServedItem] = []
            let entries: [FileEntry]
            do { entries = try await r.list(path: p) } catch let CoreError.Failed(m) {
                if try await r.exists(path: p) { throw CoreError.Failed(message: m) }
                throw ServedProblem.missing
            }
            for e in entries where !unfinished(e.name) {
                switch e.kind {
                case .file, .directory: out.append(item(e, name: e.name, in: folder))
                // A link looks like what it leads to. One that leads nowhere is left out.
                case .symlink: if let t = try? await r.stat(path: e.path), t.kind == .file || t.kind == .directory { out.append(item(t, name: e.name, in: folder)) }
                case .other: break
                }
            }
            return out
        }
    }
    /// Copies on their way have such names, for example `.a.txt.0f3c21aa.part`.
    private func unfinished(_ name: String) -> Bool { name.range(of: "^\\..*\\.[0-9a-f]{8}\\.part$", options: .regularExpression) != nil }
    public func children(_ folder: String) async throws -> [ServedItem] {
        let now = try await read(folder)
        _ = ids.compare(folder, with: now)
        ids.save()
        return now
    }
    public func changes(in folder: String) async throws -> (changed: [ServedItem], gone: [String]) {
        let now = try await read(folder)
        defer { ids.save() }
        return ids.compare(folder, with: now)
    }
    /// What others changed in the folders that were opened before.
    public func changes() async throws -> (changed: [ServedItem], gone: [String]) {
        var (changed, gone) = ([ServedItem](), [String]())
        for f in ids.listed {
            guard ids.path(f) != nil else { continue }
            do {
                let d = ids.compare(f, with: try await read(f))
                changed += d.changed
                gone += d.gone
            } catch ServedProblem.missing where f != ServedItem.root {
                ids.remove(f)
                gone.append(f)
            } catch ServedProblem.failed { continue }
        }
        ids.save()
        return (changed, gone)
    }
    public func fetch(_ id: String, to file: URL, progress: @escaping @Sendable (Double) -> Void) async throws -> ServedItem {
        let before = try await item(id)
        try await with { r in try await copy(.remote(files: r, path: r.realPath(path: path(id))), .local(path: file.path), progress) }
        return before
    }
    private func copy(_ from: Place, _ to: Place, _ progress: @escaping @Sendable (Double) -> Void) async throws {
        let t = Transfer(from: from, to: to, conflict: .overwrite)
        let report = try await withTaskCancellationHandler { try await t.run(events: Reporter(progress)) } onCancel: { t.cancel() }
        if let f = report.failed.first { throw CoreError.Failed(message: f.reason) }
    }
    private final class Reporter: TransferEvents {
        let f: @Sendable (Double) -> Void
        init(_ f: @escaping @Sendable (Double) -> Void) { self.f = f }
        func progress(progress p: TransferProgress) { if p.bytesTotal > 0 { f(Double(p.bytesDone) / Double(p.bytesTotal)) } }
        func conflict(info: ConflictInfo) async -> ConflictAnswer { .init(choice: .overwrite, forAll: true) }
    }

    private func existing(_ name: String, in parent: String, _ r: RemoteFiles) async throws -> ServedItem? {
        let p = try path(parent) + "/" + name
        guard try await r.exists(path: p) else { return nil }
        return item(try await r.stat(path: p), name: name, in: parent)
    }
    /// A folder if there is no `file`. With `mayExist`, something of that name already there is fine.
    public func create(_ name: String, in parent: String, folder: Bool, file: URL?, mayExist: Bool, progress: @escaping @Sendable (Double) -> Void) async throws -> ServedItem {
        guard !name.isEmpty, !name.contains("/") else { throw ServedProblem.failed("This name is not possible.") }
        let new = try await with { r -> ServedItem in
            if let there = try await existing(name, in: parent, r) {
                if mayExist, there.isFolder == folder { return there }
                throw ServedProblem.exists(there)
            }
            let p = try path(parent) + "/" + name
            if folder { try await r.makeDir(path: p) } else if let file { try await copy(.local(path: file.path), .remote(files: r, path: p), progress) } else { try await r.createFile(path: p) }
            return item(try await r.stat(path: p), name: name, in: parent)
        }
        ids.note(new)
        ids.save()
        return new
    }
    /// Stores new content. If somebody else changed the file since `base`, theirs stays and this one is
    /// put beside it; then `keptBoth` is true.
    public func replace(_ id: String, with file: URL, base: String, progress: @escaping @Sendable (Double) -> Void) async throws -> (item: ServedItem, keptBoth: Bool) {
        let now = try await item(id)
        if now.content != base {
            let ending = (now.name as NSString).pathExtension, stem = (now.name as NSString).deletingPathExtension
            for n in 1..<100 {
                let name = stem + " (conflict\(n == 1 ? "" : " \(n)"))" + (ending.isEmpty ? "" : "." + ending)
                do { _ = try await create(name, in: now.parent, folder: false, file: file, mayExist: false, progress: progress) } catch ServedProblem.exists { continue }
                return (now, true)
            }
            throw ServedProblem.exists(now)
        }
        try await with { r in try await copy(.local(path: file.path), .remote(files: r, path: r.realPath(path: path(id))), progress) }
        let new = try await item(id)
        ids.note(new)
        ids.save()
        return (new, false)
    }
    public func move(_ id: String, to parent: String, name: String) async throws -> ServedItem {
        guard !name.isEmpty, !name.contains("/") else { throw ServedProblem.failed("This name is not possible.") }
        let old = try await item(id)
        if old.parent == parent, old.name == name { return old }
        try await with { r in
            // Servers differ in whether a rename replaces a file. Never by accident.
            if let there = try await existing(name, in: parent, r) { throw ServedProblem.exists(there) }
            try await r.rename(from: path(id), to: path(parent) + "/" + name)
        }
        ids.move(id, to: parent, name: name)
        let new = try await item(id)
        ids.note(new)
        ids.save()
        return new
    }
    public func delete(_ id: String, withContents: Bool) async throws {
        guard id != ServedItem.root else { throw ServedProblem.failed("The start folder cannot be deleted.") }
        do {
            let i = try await item(id)
            if i.isFolder, !withContents, try await !read(id).isEmpty { throw ServedProblem.notEmpty }
            try await with { r in try await r.delete(path: path(id)) }
        } catch ServedProblem.missing {}
        ids.remove(id)
        ids.save()
    }
}
