import CoreKit
import Foundation
import Observation

public struct Question: Identifiable {
    public enum Kind {
        case hostKey(HostKeyInfo)
        case username(host: String)
        case password(user: String, host: String, failed: Bool)
        case passphrase(key: String, failed: Bool)
        case keyboard(name: String, instructions: String, prompts: [KeyboardPrompt])
    }
    public let id = UUID()
    public let kind: Kind
    /// Shown in front of this session's pane, or in the middle of the window if there is none.
    public let sessionId: UUID?
    let answer: (Answer) -> Void
}
public enum Answer {
    case cancel
    case yes
    case text(String, save: Bool)
    case texts([String])
}

@MainActor @Observable
public final class PromptCenter {
    public private(set) var open: [Question] = []
    public init() {}

    public func question(for session: UUID?) -> Question? { open.first { $0.sessionId == session } }
    public func answer(_ q: Question, _ a: Answer) {
        guard let i = open.firstIndex(where: { $0.id == q.id }) else { return }
        open.remove(at: i).answer(a)
    }
    public func cancelAll(for session: UUID) { open.filter { $0.sessionId == session }.forEach { answer($0, .cancel) } }

    func ask(_ kind: Question.Kind, session: UUID?) async -> Answer {
        let box = AnswerBox()
        return await withTaskCancellationHandler {
            await withCheckedContinuation { c in
                box.set(c)
                let q = Question(kind: kind, sessionId: session) { box.resume($0) }
                if Task.isCancelled { box.resume(.cancel) } else { open.append(q) }
            }
        } onCancel: {
            box.resume(.cancel)
            Task { @MainActor in self.open.removeAll { _ in box.done } }
        }
    }
}
private final class AnswerBox: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<Answer, Never>?
    private var finished = false
    var done: Bool { lock.withLock { finished } }
    func set(_ c: CheckedContinuation<Answer, Never>) { lock.withLock { continuation = c } }
    func resume(_ a: Answer) {
        let c = lock.withLock {
            defer { continuation = nil; finished = true }
            return continuation
        }
        c?.resume(returning: a)
    }
}

/// For work that nobody waits for: it gives up instead of asking.
final class NobodyToAsk: ConnectionPrompts {
    func verifyHostKey(info: HostKeyInfo) async -> Bool { false }
    func username(host: String) async -> String? { nil }
    func password(user: String, host: String, failed: Bool) async -> Secret? { nil }
    func keyPassphrase(key: String, failed: Bool) async -> Secret? { nil }
    func keyboardInteractive(name: String, instructions: String, prompts: [KeyboardPrompt]) async -> [String]? { nil }
    func banner(text: String) {}
    func step(kind: StepKind, text: String) {}
}

final class ConnectionAsker: ConnectionPrompts, @unchecked Sendable {
    private let center: PromptCenter
    private let session: UUID?
    private let onStep: @MainActor (StepKind, String) -> Void
    init(_ center: PromptCenter, session: UUID? = nil, onStep: @escaping @MainActor (StepKind, String) -> Void = { _, _ in }) {
        (self.center, self.session, self.onStep) = (center, session, onStep)
    }
    func verifyHostKey(info: HostKeyInfo) async -> Bool {
        if case .yes = await center.ask(.hostKey(info), session: session) { true } else { false }
    }
    func username(host: String) async -> String? {
        if case .text(let t, _) = await center.ask(.username(host: host), session: session) { t } else { nil }
    }
    func password(user: String, host: String, failed: Bool) async -> Secret? {
        if case .text(let t, let save) = await center.ask(.password(user: user, host: host, failed: failed), session: session) { Secret(text: t, save: save) } else { nil }
    }
    func keyPassphrase(key: String, failed: Bool) async -> Secret? {
        if case .text(let t, let save) = await center.ask(.passphrase(key: key, failed: failed), session: session) { Secret(text: t, save: save) } else { nil }
    }
    func keyboardInteractive(name: String, instructions: String, prompts: [KeyboardPrompt]) async -> [String]? {
        if case .texts(let t) = await center.ask(.keyboard(name: name, instructions: instructions, prompts: prompts), session: session) { t } else { nil }
    }
    func banner(text: String) { Task { @MainActor in self.onStep(.note, text) } }
    func step(kind: StepKind, text: String) { Task { @MainActor in self.onStep(kind, text) } }
}
