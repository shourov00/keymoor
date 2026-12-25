import Foundation

public enum PaneAxis: String, Codable, Sendable { case horizontal, vertical }

public indirect enum PaneTree<Leaf: Hashable>: Equatable {
    public typealias Axis = PaneAxis
    case leaf(Leaf)
    case split(Axis, Double, PaneTree, PaneTree)

    public var leaves: [Leaf] {
        switch self {
        case .leaf(let l): [l]
        case .split(_, _, let a, let b): a.leaves + b.leaves
        }
    }
    public func map<T>(_ f: (Leaf) -> T) -> PaneTree<T> {
        switch self {
        case .leaf(let l): .leaf(f(l))
        case .split(let x, let r, let a, let b): .split(x, r, a.map(f), b.map(f))
        }
    }
    public func inserting(_ new: Leaf, beside old: Leaf, _ axis: Axis, before: Bool = false) -> PaneTree {
        switch self {
        case .leaf(let l) where l == old: before ? .split(axis, 0.5, .leaf(new), self) : .split(axis, 0.5, self, .leaf(new))
        case .leaf: self
        case .split(let x, let r, let a, let b): .split(x, r, a.inserting(new, beside: old, axis, before: before), b.inserting(new, beside: old, axis, before: before))
        }
    }
    public func removing(_ leaf: Leaf) -> PaneTree? {
        switch self {
        case .leaf(let l): return l == leaf ? nil : self
        case .split(let x, let r, let a, let b):
            guard let a = a.removing(leaf) else { return b }
            guard let b = b.removing(leaf) else { return a }
            return .split(x, r, a, b)
        }
    }
    public func swapping(_ p: Leaf, _ q: Leaf) -> PaneTree { map { $0 == p ? q : $0 == q ? p : $0 } }

    /// Splits are addressed by the way to them: `false` is the first half.
    public func settingRatio(_ ratio: Double, at path: [Bool]) -> PaneTree {
        guard case .split(let x, let r, let a, let b) = self else { return self }
        guard let next = path.first else { return .split(x, min(max(ratio, 0.08), 0.92), a, b) }
        let rest = Array(path.dropFirst())
        return next ? .split(x, r, a, b.settingRatio(ratio, at: rest)) : .split(x, r, a.settingRatio(ratio, at: rest), b)
    }
    public func balanced() -> PaneTree {
        guard case .split(let x, _, let a, let b) = self else { return self }
        func weight(_ t: PaneTree) -> Double {
            if case .split(let y, _, let c, let d) = t, x == y { return weight(c) + weight(d) }
            return 1
        }
        let (p, q) = (weight(a), weight(b))
        return .split(x, p / (p + q), a.balanced(), b.balanced())
    }

    public struct Frame: Equatable, Sendable {
        public var x, y, width, height: Double
        public init(x: Double, y: Double, width: Double, height: Double) { (self.x, self.y, self.width, self.height) = (x, y, width, height) }
        var midX: Double { x + width / 2 }
        var midY: Double { y + height / 2 }
    }
    public struct Divider: Equatable {
        public var path: [Bool]
        public var axis: Axis
        public var area: Frame
        public var position: Double
    }
    public func layout(in f: Frame, gap: Double = 0) -> (panes: [(leaf: Leaf, frame: Frame)], dividers: [Divider]) {
        var panes: [(leaf: Leaf, frame: Frame)] = []
        var dividers: [Divider] = []
        func place(_ t: PaneTree, _ f: Frame, _ path: [Bool]) {
            switch t {
            case .leaf(let l): panes.append((leaf: l, frame: f))
            case .split(let x, let r, let a, let b):
                if x == .horizontal {
                    let w = max(0, f.width - gap)
                    place(a, .init(x: f.x, y: f.y, width: w * r, height: f.height), path + [false])
                    place(b, .init(x: f.x + w * r + gap, y: f.y, width: w * (1 - r), height: f.height), path + [true])
                    dividers.append(.init(path: path, axis: x, area: f, position: f.x + w * r + gap / 2))
                } else {
                    let h = max(0, f.height - gap)
                    place(a, .init(x: f.x, y: f.y, width: f.width, height: h * r), path + [false])
                    place(b, .init(x: f.x, y: f.y + h * r + gap, width: f.width, height: h * (1 - r)), path + [true])
                    dividers.append(.init(path: path, axis: x, area: f, position: f.y + h * r + gap / 2))
                }
            }
        }
        place(self, f, [])
        return (panes, dividers)
    }

    public enum Direction: Sendable { case left, right, up, down }
    public func neighbour(of leaf: Leaf, _ d: Direction) -> Leaf? {
        let panes = layout(in: .init(x: 0, y: 0, width: 1000, height: 1000)).panes
        guard let me = panes.first(where: { $0.leaf == leaf })?.frame else { return nil }
        let e = 0.01
        func gap(_ f: Frame) -> Double? {
            let beside = f.y < me.y + me.height - e && f.y + f.height > me.y + e
            let above = f.x < me.x + me.width - e && f.x + f.width > me.x + e
            switch d {
            case .left: return beside && f.x + f.width <= me.x + e ? me.x - f.x - f.width : nil
            case .right: return beside && f.x >= me.x + me.width - e ? f.x - me.x - me.width : nil
            case .up: return above && f.y + f.height <= me.y + e ? me.y - f.y - f.height : nil
            case .down: return above && f.y >= me.y + me.height - e ? f.y - me.y - me.height : nil
            }
        }
        // The nearest one, and among equals the one most in line.
        return panes.compactMap { p in gap(p.frame).map { (p, $0 * 1000 + abs(p.frame.midX - me.midX) + abs(p.frame.midY - me.midY)) } }.min { $0.1 < $1.1 }?.0.leaf
    }

    public static func grid(_ leaves: [Leaf]) -> PaneTree? {
        guard !leaves.isEmpty else { return nil }
        func line(_ parts: [PaneTree], _ axis: Axis) -> PaneTree {
            guard parts.count > 1 else { return parts[0] }
            return .split(axis, 1 / Double(parts.count), parts[0], line(Array(parts.dropFirst()), axis))
        }
        let columns = Int(Double(leaves.count).squareRoot().rounded(.up))
        let rows = stride(from: 0, to: leaves.count, by: columns).map { line(leaves[$0..<min($0 + columns, leaves.count)].map { .leaf($0) }, .horizontal) }
        return line(rows, .vertical)
    }
}

extension PaneTree where Leaf == Int {
    private struct Node: Codable {
        var pane: Int?
        var axis: Axis?
        var ratio: Double?
        var parts: [Node]?
    }
    /// For saved workspaces, where panes are numbered.
    public var json: String {
        func node(_ t: PaneTree) -> Node {
            switch t {
            case .leaf(let i): Node(pane: i)
            case .split(let x, let r, let a, let b): Node(axis: x, ratio: r, parts: [node(a), node(b)])
            }
        }
        return (try? JSONEncoder().encode(node(self))).map { String(decoding: $0, as: UTF8.self) } ?? ""
    }
    /// `nil` unless each pane appears exactly once.
    public init?(json: String, count: Int) {
        guard let n = try? JSONDecoder().decode(Node.self, from: Data(json.utf8)) else { return nil }
        func tree(_ n: Node) -> PaneTree? {
            if let p = n.pane { return .leaf(p) }
            guard let x = n.axis, let r = n.ratio, let parts = n.parts, parts.count == 2, let a = tree(parts[0]), let b = tree(parts[1]) else { return nil }
            return .split(x, min(max(r, 0.08), 0.92), a, b)
        }
        guard let t = tree(n), t.leaves.sorted() == Array(0..<count) else { return nil }
        self = t
    }
}
