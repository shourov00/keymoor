@_exported import CoreKit
import Foundation
import Observation

@MainActor @Observable
public final class Library {
    @ObservationIgnored let core: Core
    public private(set) var vaults: [Vault] = []
    public private(set) var hosts: [HostEntry] = []
    public private(set) var groups: [GroupEntry] = []
    public private(set) var keys: [KeyEntry] = []
    public private(set) var identities: [IdentityEntry] = []
    public private(set) var snippets: [SnippetEntry] = []
    public private(set) var folders: [SnippetFolderEntry] = []
    public private(set) var rules: [PortRuleEntry] = []
    public private(set) var knownHosts: [KnownHostEntry] = []
    public private(set) var workspaces: [WorkspaceEntry] = []
    public private(set) var themes: [ThemeEntry] = []
    public private(set) var logs: [SessionLogEntry] = []
    public private(set) var clouds: [CloudAccountEntry] = []
    public private(set) var recent: [RecentHost] = []
    @ObservationIgnored private var hostIndex: [String: HostEntry] = [:]
    @ObservationIgnored private var groupIndex: [String: GroupEntry] = [:]
    public var hiddenVaults = Set<String>()

    init(core: Core) {
        self.core = core
        refresh(Set([.host, .group, .key, .identity, .snippet, .snippetFolder, .portRule, .knownHost, .workspace, .theme, .sessionLog, .cloudAccount]))
    }

    public func refresh(_ kinds: Set<ItemKind>) {
        vaults = (try? core.vaults()) ?? vaults
        for k in kinds {
            switch k {
            case .host:
                hosts = ((try? core.hosts(vaultId: nil)) ?? []).sorted { ($0.value.sortOrder, $0.value.title.lowercased(), $0.id) < ($1.value.sortOrder, $1.value.title.lowercased(), $1.id) }
                hostIndex = Dictionary(hosts.map { ($0.id, $0) }) { a, _ in a }
                refreshRecent()
            case .group:
                groups = ((try? core.groups(vaultId: nil)) ?? []).sorted { ($0.value.sortOrder, $0.value.label.lowercased(), $0.id) < ($1.value.sortOrder, $1.value.label.lowercased(), $1.id) }
                groupIndex = Dictionary(groups.map { ($0.id, $0) }) { a, _ in a }
            case .key: keys = ((try? core.keys(vaultId: nil)) ?? []).sorted { $0.value.label.lowercased() < $1.value.label.lowercased() }
            case .identity: identities = ((try? core.identities(vaultId: nil)) ?? []).sorted { $0.value.label.lowercased() < $1.value.label.lowercased() }
            case .snippet: snippets = ((try? core.snippets(vaultId: nil)) ?? []).sorted { ($0.value.sortOrder, $0.value.label.lowercased()) < ($1.value.sortOrder, $1.value.label.lowercased()) }
            case .snippetFolder: folders = ((try? core.snippetFolders(vaultId: nil)) ?? []).sorted { ($0.value.sortOrder, $0.value.label.lowercased()) < ($1.value.sortOrder, $1.value.label.lowercased()) }
            case .portRule: rules = ((try? core.portRules(vaultId: nil)) ?? []).sorted { $0.value.label.lowercased() < $1.value.label.lowercased() }
            case .knownHost: knownHosts = ((try? core.knownHosts(vaultId: nil)) ?? []).sorted { $0.value.address < $1.value.address }
            case .workspace: workspaces = ((try? core.workspaces(vaultId: nil)) ?? []).sorted { $0.value.label.lowercased() < $1.value.label.lowercased() }
            case .theme: themes = ((try? core.themes(vaultId: nil)) ?? []).sorted { $0.value.name.lowercased() < $1.value.name.lowercased() }
            case .sessionLog: logs = ((try? core.sessionLogs(vaultId: nil)) ?? []).sorted { $0.value.startedAt > $1.value.startedAt }
            case .cloudAccount: clouds = (try? core.cloudAccounts(vaultId: nil)) ?? []
            case .setting, .logChunk, .credentialOverride: break
            }
        }
    }
    func refreshRecent() { recent = ((try? core.recentHosts(limit: 30)) ?? []).filter { hostIndex[$0.hostId] != nil } }

    public func vault(_ id: String) -> Vault? { vaults.first { $0.id == id } }
    public func canEdit(_ vault: String) -> Bool { self.vault(vault).map { $0.role != .viewer } ?? false }
    public func host(_ id: String) -> HostEntry? { hosts.isEmpty ? nil : hostIndex[id] }
    public func group(_ id: String?) -> GroupEntry? { groups.isEmpty ? nil : id.flatMap { groupIndex[$0] } }

    public func subgroups(of id: String?) -> [GroupEntry] {
        // A group whose parent is missing (not synced yet, deleted elsewhere) shows up at the top.
        groups.filter { g in !hiddenVaults.contains(g.vaultId) && (g.value.parentId == id || (id == nil && group(g.value.parentId) == nil)) }
    }
    /// From the top down, without the group itself.
    public func path(to id: String?) -> [GroupEntry] {
        var out: [GroupEntry] = []
        var at = group(id)
        while let g = at, !out.contains(where: { $0.id == g.id }) {
            out.insert(g, at: 0)
            at = group(g.value.parentId)
        }
        return out
    }
    public func hosts(under id: String) -> [HostEntry] {
        var groups: Set<String> = [id]
        var grew = true
        while grew {
            let more = self.groups.filter { $0.value.parentId.map(groups.contains) == true && !groups.contains($0.id) }.map(\.id)
            grew = !more.isEmpty
            groups.formUnion(more)
        }
        return hosts.filter { $0.value.groupId.map(groups.contains) == true }
    }
    public func canMove(group id: String, into target: String?) -> Bool { !path(to: target).contains { $0.id == id } }

    public var tags: [String] { Set(hosts.flatMap(\.value.tags)).sorted { $0.localizedStandardCompare($1) == .orderedAscending } }

    /// Hosts of one level, or of all levels while searching. A host must have all `tags`.
    public func hosts(in group: String?, search: String = "", tags: Set<String> = [], sort: HostSort = .custom) -> [HostEntry] {
        let visible = hosts.filter { !hiddenVaults.contains($0.vaultId) && tags.isSubset(of: $0.value.tags) }
        if !search.isEmpty {
            return visible.compactMap { h in
                let fields = [h.value.label, h.value.address] + h.value.tags + path(to: h.value.groupId).map(\.value.label)
                return fields.enumerated().compactMap { i, f in Fuzzy.score(search, f).map { $0 - Double(min(i, 2)) * 3 } }.max().map { (h, $0) }
            }.sorted { $0.1 > $1.1 }.map(\.0)
        }
        let level = tags.isEmpty ? visible.filter { $0.value.groupId == group || (group == nil && self.group($0.value.groupId) == nil) } : visible
        switch sort {
        case .custom: return level
        case .name: return level.sorted { $0.value.title.localizedStandardCompare($1.value.title) == .orderedAscending }
        case .recent:
            let at = Dictionary(recent.map { ($0.hostId, $0.at) }) { a, _ in a }
            return level.sorted { (at[$0.id] ?? 0, $1.value.title) > (at[$1.id] ?? 0, $0.value.title) }
        }
    }
    /// The saved host a user means by `name`, `address` or `user@address:port`.
    public func savedHost(matching t: QuickTarget) -> HostEntry? {
        hosts.first { h in
            guard h.value.address.lowercased() == t.address.lowercased() || h.value.label.lowercased() == t.address.lowercased() else { return false }
            return (t.user == nil || h.value.settings.username == t.user) && (t.port == nil || (h.value.settings.port ?? 22) == t.port)
        }
    }
}

/// `ssh -p 2222 user@host`, `user@host:22`, `[::1]:22`, `ssh://…`, `telnet host 23`, `mosh user@host`
public struct QuickTarget: Equatable, Sendable {
    public var `protocol` = HostProtocol.ssh
    public var user: String?
    public var address: String
    public var port: UInt16?

    public init?(_ text: String) {
        var words = text.trimmingCharacters(in: .whitespacesAndNewlines).split(separator: " ").map(String.init)
        guard let first = words.first else { return nil }
        var named = true
        switch first.lowercased() {
        case "ssh": break
        case "telnet": self.protocol = .telnet
        case "mosh": self.protocol = .mosh
        default: named = false
        }
        if named { words.removeFirst() }
        var port: UInt16?
        var user: String?
        var target: String?
        var i = 0
        while i < words.count {
            let w = words[i]
            if w == "-p" || w == "-l", i + 1 < words.count {
                if w == "-p" {
                    guard let p = UInt16(words[i + 1]) else { return nil }
                    port = p
                } else { user = words[i + 1] }
                i += 1
            } else if w.hasPrefix("-p"), let p = UInt16(w.dropFirst(2)) {
                port = p
            } else if w.hasPrefix("-") {
                return nil
            } else if target == nil {
                target = w
            } else if self.protocol == .telnet, port == nil, let p = UInt16(w) {
                port = p
            } else { return nil }
            i += 1
        }
        guard var t = target else { return nil }
        if let r = t.range(of: "://") {
            switch t[..<r.lowerBound].lowercased() {
            case "ssh": self.protocol = .ssh
            case "telnet": self.protocol = .telnet
            case "mosh": self.protocol = .mosh
            default: return nil
            }
            t = String(t[r.upperBound...].prefix { $0 != "/" })
        }
        if let at = t.lastIndex(of: "@") {
            user = String(t[..<at])
            t = String(t[t.index(after: at)...])
        }
        if t.hasPrefix("["), let end = t.firstIndex(of: "]") {
            let rest = t[t.index(after: end)...]
            if rest.hasPrefix(":") {
                guard let p = UInt16(rest.dropFirst()) else { return nil }
                port = p
            } else if !rest.isEmpty { return nil }
            t = String(t[t.index(after: t.startIndex)..<end])
        } else if t.filter({ $0 == ":" }).count == 1, let colon = t.firstIndex(of: ":") {
            guard let p = UInt16(t[t.index(after: colon)...]) else { return nil }
            port = p
            t = String(t[..<colon])
        }
        let allowed = t.allSatisfy { $0.isLetter || $0.isNumber || ".-_:%".contains($0) }
        guard !t.isEmpty, allowed, user?.isEmpty != true, port != 0 else { return nil }
        (address, self.user, self.port) = (t, user, port)
    }
    public var host: SavedHost {
        var h = blankHost()
        h.address = address
        h.settings.username = user
        if self.protocol == .telnet { h.settings.telnetPort = port } else { h.settings.port = port }
        if self.protocol != .ssh { h.settings.protocol = self.protocol }
        return h
    }
}

public enum Fuzzy {
    /// `nil` if it does not match. Better matches score higher.
    public static func score(_ query: String, _ text: String) -> Double? {
        let q = Array(query.lowercased().filter { !$0.isWhitespace }), t = Array(text.lowercased())
        guard !q.isEmpty else { return 0 }
        guard q.count <= t.count else { return nil }
        let original = Array(text)
        func starts(_ i: Int) -> Bool {
            guard i > 0 else { return true }
            let before = t[i - 1]
            return !before.isLetter && !before.isNumber || (i < original.count && original.count == t.count && original[i].isUppercase && original[i - 1].isLowercase)
        }
        // Best score of matching q[...j] with q[j] at t[i].
        var previous = [Double?](repeating: nil, count: t.count)
        for (j, c) in q.enumerated() {
            var current = [Double?](repeating: nil, count: t.count)
            var best: Double?
            for i in t.indices {
                if j > 0, i > 1, let p = previous[i - 2] { best = max(best ?? -.infinity, p) }
                guard t[i] == c else { continue }
                let value = starts(i) ? 8.0 : 1.0
                if j == 0 {
                    current[i] = value + (i == 0 ? 6 : 0)
                } else {
                    let along = i > 0 ? previous[i - 1].map { $0 + value + 5 } : nil
                    let jump = best.map { $0 + value - 2 }
                    current[i] = [along, jump].compactMap { $0 }.max()
                }
            }
            previous = current
        }
        return previous.compactMap { $0 }.max().map { $0 - Double(t.count - q.count) * 0.05 }
    }
}
