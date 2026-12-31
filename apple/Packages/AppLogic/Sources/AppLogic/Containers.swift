import CoreKit
import Foundation
import Observation

/// What Docker or Podman says about its containers, read every few seconds while a page shows it.
@MainActor @Observable
public final class ContainerWatch {
    public struct Point: Sendable { public let at: Date; public let host: ContainerHost }
    /// What each moment of the last minutes was, with the amounts turned into rates.
    public struct History: Sendable {
        public var cpu: [Double?] = [], memory: [Double?] = [], received: [Double?] = [], sent: [Double?] = [], read: [Double?] = [], written: [Double?] = []
    }
    /// About six minutes.
    public static let kept = 72
    static let interval = 4.0

    public private(set) var points: [Point] = []
    public private(set) var problem = ""
    @ObservationIgnored private unowned let server: ServerWatch
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var lookers = 0

    init(_ server: ServerWatch) { self.server = server }

    public var now: ContainerHost? { points.last?.host }

    /// Each call needs one of `rest`.
    public func look() {
        lookers += 1
        if task == nil { read() }
    }
    public func rest() {
        lookers = max(0, lookers - 1)
        if lookers == 0 { task?.cancel(); task = nil }
    }
    /// At once, after something was changed.
    public func again() {
        task?.cancel()
        read()
    }
    private func read() {
        task = Task { [weak self] in
            while !Task.isCancelled, let self {
                do {
                    let h = try await self.server.inspector.containers()
                    guard !Task.isCancelled else { return }
                    self.points = Array((self.points + [Point(at: .now, host: h)]).suffix(Self.kept))
                    self.problem = ""
                } catch {
                    guard !Task.isCancelled else { return }
                    self.problem = error.userText ?? ""
                }
                // Measuring takes the engine a second or two, so asking more often helps nobody.
                try? await Task.sleep(for: .seconds(Self.interval))
            }
        }
    }

    /// Of several containers, added up.
    public func history(_ names: [String]) -> History {
        let each = names.map { one($0) }
        func add(_ k: KeyPath<History, [Double?]>) -> [Double?] {
            points.indices.map { i in
                let v = each.compactMap { $0[keyPath: k][i] }
                return v.isEmpty ? nil : v.reduce(0, +)
            }
        }
        return History(cpu: add(\.cpu), memory: add(\.memory), received: add(\.received), sent: add(\.sent), read: add(\.read), written: add(\.written))
    }
    private func one(_ name: String) -> History {
        let of = points.map { p in (at: p.at, c: p.host.containers.first { $0.name == name }) }
        func per(_ k: KeyPath<ContainerUse, UInt64?>) -> [Double?] {
            of.indices.map { i in
                guard i > 0, let now = of[i].c?[keyPath: k], let then = of[i - 1].c?[keyPath: k], now >= then else { return nil }
                let s = of[i].at.timeIntervalSince(of[i - 1].at)
                return s > 0 ? Double(now - then) / s : nil
            }
        }
        return History(cpu: of.map { $0.c?.cpu }, memory: of.map { $0.c?.memory.map { Double($0) } }, received: per(\.received), sent: per(\.sent), read: per(\.read), written: per(\.written))
    }
}

extension ContainerUse {
    /// Compose puts the project in front of every name, which says nothing under the project's heading.
    public var shortName: String {
        guard !project.isEmpty, name.hasPrefix(project), let next = name.dropFirst(project.count).first, next == "-" || next == "_" else { return name }
        return String(name.dropFirst(project.count + 1))
    }
    public var exitCode: Int? {
        guard let r = status.range(of: #"^Exited \((\d+)\)"#, options: .regularExpression) else { return nil }
        return Int(status[r].dropFirst(8).dropLast())
    }
}
