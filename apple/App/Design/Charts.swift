import AppLogic
import Charts
import SwiftUI

struct TimeChart: View {
    enum Form { case area, line, bars }
    struct Series { let name: String; let color: Color; let values: [Double?] }

    let title: String
    let times: [Date]
    let series: [Series]
    let format: (Double) -> String
    var form = Form.area
    /// Seconds that each bar covers.
    var step = 0.0
    /// The top of the scale; without it the data decides.
    var max: Double?
    var height = 150.0
    var note = ""
    var more: (Int) -> [(String, String)] = { _ in [] }
    @State private var pointed: Date?
    @State private var table = false

    var body: some View {
        Box(title) {
            if times.isEmpty { Text("No data").foregroundStyle(Look.textFaint).frame(maxWidth: .infinity, minHeight: height) }
            else if table { rows } else { plot }
        } extra: {
            if !note.isEmpty { Text(note).lineLimit(1) }
            if series.count > 1 { legend }
            Button { table.toggle() } label: { Image(systemName: table ? "chart.xyaxis.line" : "tablecells") }.buttonStyle(.plain).help(table ? "As a chart" : "As a table").accessibilityLabel(table ? "\(title) as a chart" : "\(title) as a table")
        }
    }
    private var legend: some View {
        HStack(spacing: 10) {
            ForEach(series, id: \.name) { s in
                HStack(spacing: 5) { RoundedRectangle(cornerRadius: 2).fill(s.color).frame(width: 10, height: form == .bars ? 10 : 3); Text(s.name).font(.caption).foregroundStyle(Look.textSoft).lineLimit(1) }
            }
        }
        .accessibilityHidden(true)
    }

    /// One value of one series. `run` changes after a pause, so that no line crosses it.
    private struct Point: Identifiable { let id: Int; let at: Date; let value: Double; let base: Double; let series: String; let run: String }
    private var points: [Point] {
        var all: [Point] = []
        let usual = times.count > 2 ? times[times.count - 1].timeIntervalSince(times[0]) / Double(times.count - 1) : .infinity
        var below = [Double](repeating: 0, count: times.count)
        for s in series {
            var run = 0
            for (i, t) in times.enumerated() where i < s.values.count {
                if form != .bars, i > 0, t.timeIntervalSince(times[i - 1]) > Swift.max(15, usual * 5) { run += 1 }
                guard let v = s.values[i] else { run += 1; continue }
                if form == .bars, v == 0 { continue }
                all.append(.init(id: all.count, at: t, value: below[i] + v, base: below[i], series: s.name, run: "\(s.name) \(run)"))
                if form == .bars { below[i] += v }
            }
        }
        return all
    }
    private func color(_ name: String) -> Color { series.first { $0.name == name }?.color ?? Look.chart1 }
    private var chosen: Int? {
        guard let p = pointed, !times.isEmpty else { return nil }
        if form == .bars { return times.lastIndex { $0 <= p } ?? 0 }
        return times.indices.min { abs(times[$0].timeIntervalSince(p)) < abs(times[$1].timeIntervalSince(p)) }
    }
    private var plot: some View {
        let first = times[0], last = form == .bars ? times[times.count - 1].addingTimeInterval(step) : Swift.max(times[times.count - 1], times[0].addingTimeInterval(1))
        let chosen = chosen
        return Chart {
            ForEach(points) { p in
                switch form {
                case .area:
                    AreaMark(x: .value("Time", p.at), y: .value("Value", p.value), series: .value("Run", p.run), stacking: .unstacked).foregroundStyle(color(p.series).opacity(0.12))
                    LineMark(x: .value("Time", p.at), y: .value("Value", p.value), series: .value("Run", p.run)).foregroundStyle(color(p.series)).lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                case .line:
                    LineMark(x: .value("Time", p.at), y: .value("Value", p.value), series: .value("Run", p.run)).foregroundStyle(color(p.series)).lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                case .bars:
                    RectangleMark(xStart: .value("From", p.at.addingTimeInterval(step * 0.08)), xEnd: .value("To", p.at.addingTimeInterval(step * 0.92)), yStart: .value("Below", p.base), yEnd: .value("Value", p.value)).foregroundStyle(color(p.series)).cornerRadius(2)
                }
            }
            if let chosen {
                RuleMark(x: .value("Time", form == .bars ? times[chosen].addingTimeInterval(step / 2) : times[chosen])).foregroundStyle(Look.lineStrong).lineStyle(StrokeStyle(lineWidth: 1))
                    .annotation(position: .top, spacing: 0, overflowResolution: .init(x: .fit(to: .chart), y: .fit(to: .chart))) { tip(chosen) }
            }
        }
        .chartXScale(domain: first...last)
        .chartYScale(domain: 0...top)
        .chartXAxis { AxisMarks(values: .automatic(desiredCount: 3)) { _ in AxisValueLabel(collisionResolution: .greedy(minimumSpacing: 16)).font(.caption2).foregroundStyle(Look.textFaint) } }
        // The last time would run over the edge of the card.
        .chartPlotStyle { $0.padding(.trailing, 24) }
        .chartYAxis {
            AxisMarks(position: .leading, values: ticks) { v in
                AxisGridLine().foregroundStyle(Look.line)
                AxisValueLabel { if let n = v.as(Double.self) { Text(format(n)).monospacedDigit().foregroundStyle(Look.textFaint) } }
            }
        }
        .chartLegend(.hidden)
        .chartXSelection(value: $pointed)
        .chartOverlay { chart in hover(chart) }
        .frame(height: height)
        .accessibilityElement().accessibilityLabel(title).accessibilityValue(series.map { s in "\(s.name): \(s.values.last.flatMap { $0 }.map(format) ?? "nothing")" }.joined(separator: ", "))
    }
    private func hover(_ chart: ChartProxy) -> some View {
        GeometryReader { g in
            Color.clear.contentShape(.rect).onContinuousHover { phase in
                switch phase {
                case .active(let at):
                    guard let frame = chart.plotFrame else { return }
                    pointed = chart.value(atX: at.x - g[frame].minX, as: Date.self)
                case .ended: pointed = nil
                }
            }
        }
        .allowsHitTesting(hovers)
    }
    private var hovers: Bool {
        #if os(macOS)
        true
        #else
        // Fingers choose with the chart's own gesture, which this would keep from it.
        false
        #endif
    }
    private func tip(_ i: Int) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(name(i)).foregroundStyle(Look.textFaint)
            ForEach(series.reversed(), id: \.name) { s in
                HStack(spacing: 6) { RoundedRectangle(cornerRadius: 2).fill(s.color).frame(width: 9, height: 9); Text(s.values[safe: i].flatMap { $0 }.map(format) ?? "–").fontWeight(.semibold).monospacedDigit(); Text(s.name).foregroundStyle(Look.textSoft) }
            }
            ForEach(more(i), id: \.0) { k, v in Text("\(v) \(k)").foregroundStyle(Look.textSoft).monospacedDigit() }
        }
        .font(.caption).foregroundStyle(Look.text).padding(8).floating(8).fixedSize()
    }
    private func name(_ i: Int) -> String {
        let t = times[i]
        guard form == .bars else { return t.formatted(date: .abbreviated, time: .standard) }
        return step >= 86400 ? t.formatted(date: .abbreviated, time: .omitted) : (t..<t.addingTimeInterval(step)).formatted(.interval.day().month(.abbreviated).hour().minute())
    }

    private var top: Double { ticks.last ?? 1 }
    private var ticks: [Double] {
        if let max, max > 0 { return [0, max / 2, max] }
        let most = times.indices.map { i in
            let v = series.map { $0.values[safe: i].flatMap { $0 } ?? 0 }
            return form == .bars ? v.reduce(0, +) : v.max() ?? 0
        }.max() ?? 0
        guard most > 0 else { return [0, 1] }
        let raw = most / 3, power = pow(10, floor(log10(raw)))
        var step = [1, 2, 2.5, 5, 10].map { $0 * power }.first { $0 >= raw * 0.999 } ?? raw
        if form == .bars { step = Swift.max(1, step.rounded(.up)) }
        return (0...Int((most / step * 0.999).rounded(.up))).map { Double($0) * step }
    }

    private var rows: some View {
        ScrollView([.vertical, .horizontal]) {
            Grid(alignment: .trailing, horizontalSpacing: 18, verticalSpacing: 5) {
                GridRow { Text("Time"); ForEach(series, id: \.name) { Text($0.name) }; ForEach(more(0), id: \.0) { k, _ in Text(k) } }.foregroundStyle(Look.textFaint)
                ForEach(Array(times.indices.suffix(400).reversed()), id: \.self) { i in
                    GridRow { Text(name(i)); ForEach(series, id: \.name) { s in Text(s.values[safe: i].flatMap { $0 }.map(format) ?? "–") }; ForEach(more(i), id: \.0) { _, v in Text(v) } }
                }
            }
            .font(.caption).monospacedDigit().padding(.trailing, 12)
        }
        .frame(height: height)
    }
}

struct Ranking: View {
    struct Row { let name: String; let count: UInt64; var detail = ""; var tone: Tone? }
    let title: String
    let list: [Row]
    var empty = "Nothing"
    var pick: ((String) -> Void)?
    @State private var all = false
    var body: some View {
        let most = Double(max(1, list.map(\.count).max() ?? 1))
        Box(title) {
            if list.isEmpty { Text(empty).foregroundStyle(Look.textFaint) }
            VStack(spacing: 9) {
                ForEach(all ? list : Array(list.prefix(8)), id: \.name) { r in
                    let row = VStack(spacing: 4) {
                        HStack(spacing: 6) {
                            if let t = r.tone { ToneDot(tone: t) }
                            Text(r.name).lineLimit(1).truncationMode(.middle).help(r.name)
                            if !r.detail.isEmpty { Text(r.detail).font(.caption).foregroundStyle(Look.textFaint).lineLimit(1) }
                            Spacer(minLength: 8)
                            Text(r.count.formatted()).monospacedDigit().foregroundStyle(Look.textSoft)
                        }
                        Capsule().fill(Look.hover).frame(height: 4).overlay(alignment: .leading) { GeometryReader { g in Capsule().fill(Look.chart1).frame(width: max(3, g.size.width * Double(r.count) / most)) } }
                    }
                    .contentShape(.rect)
                    if let pick { Button { pick(r.name) } label: { row }.buttonStyle(.plain) } else { row }
                }
            }
            .font(.callout)
            if list.count > 8 { Button(all ? "Show Less" : "Show \(list.count - 8) More") { all.toggle() }.buttonStyle(.borderless) }
        }
    }
}

/// One bar for each check or day, the newest on the right. A failed one is taller as well as red.
struct Beats: View {
    let bars: [Beat.Result?]
    let label: String
    var height = 22.0
    var body: some View {
        Canvas { c, size in
            let slot = size.width / Double(max(1, bars.count)), wide = max(1.5, min(7, slot - 2))
            for (i, b) in bars.enumerated() {
                let tall = b == .down ? size.height : b == nil ? size.height * 0.35 : size.height * 0.72
                let color = switch b { case .up: Look.ok; case .down: Look.bad; case .unsure: Look.warn; case nil: Look.line }
                c.fill(Path(roundedRect: .init(x: slot * Double(i) + (slot - wide) / 2, y: (size.height - tall) / 2, width: wide, height: tall), cornerRadius: wide / 2), with: .color(color))
            }
        }
        .frame(height: height).accessibilityElement().accessibilityLabel(label)
    }
    static func of(_ beats: [Beat], _ n: Int) -> [Beat.Result?] {
        Array(repeating: nil, count: max(0, n - beats.count)) + beats.suffix(n).map(\.result)
    }
}
