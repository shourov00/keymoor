import Foundation

extension CoreError {
    /// What to tell the user. Empty when they cancelled themselves.
    public var text: String {
        switch self {
        case .Cancelled: ""
        case .Locked(let m), .ReadOnly(let m), .Login(let m), .Offline(let m), .NeedsRoot(let m), .Failed(let m): m.prefix(1).uppercased() + m.dropFirst()
        }
    }
    public var isCancelled: Bool {
        if case .Cancelled = self { true } else { false }
    }
}

extension Error {
    /// The message of a core error, or the system's own wording. `nil` if there is nothing to say.
    public var userText: String? {
        if let e = self as? CoreError { return e.isCancelled ? nil : e.text }
        if self is CancellationError { return nil }
        return localizedDescription
    }
}

extension SessionState {
    public var isOver: Bool {
        switch self {
        case .ended, .failed, .closed: true
        default: false
        }
    }
}

extension FileEntry {
    public var isFolder: Bool { kind == .directory || linksToDirectory }
    public var permissions: String {
        guard let mode else { return "" }
        return (0..<9).map { mode & (1 << (8 - $0)) != 0 ? ["r", "w", "x"][$0 % 3] : "-" }.joined()
    }
}

extension SavedHost {
    public var title: String { label.isEmpty ? address : label }
}

extension HostEntry: Identifiable {}
extension GroupEntry: Identifiable {}
extension KeyEntry: Identifiable {}
extension IdentityEntry: Identifiable {}
extension SnippetEntry: Identifiable {}
extension SnippetFolderEntry: Identifiable {}
extension PortRuleEntry: Identifiable {}
extension KnownHostEntry: Identifiable {}
extension WorkspaceEntry: Identifiable {}
extension ThemeEntry: Identifiable {}
extension SessionLogEntry: Identifiable {}
extension CloudAccountEntry: Identifiable {}
extension Vault: Identifiable {}
extension WaitingDevice: Identifiable {}
