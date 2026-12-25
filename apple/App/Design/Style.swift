import AppLogic
import SwiftUI

// The Mac and iPad surfaces, accent and meaning colours are shared with the web version: `design/tokens.json`.

extension Look {
    #if os(macOS)
    static let window = Paper.window
    static let panel = Paper.panel
    static let raised = Paper.raised
    static let line = Paper.line
    static let lineStrong = Color(nsColor: .tertiaryLabelColor)
    static let hover = Paper.hover
    static let field = Paper.field
    static let cardRadius = 12.0
    static let icon = 40.0
    /// Left and right of a page.
    static let side = 28.0
    static let gap = 14.0
    /// The least a card needs.
    static let card = 290.0
    /// Between the rows of a table.
    static let row = 13.0
    #else
    static let window = surface(Paper.window, phone: .systemBackground)
    static let panel = surface(Paper.panel, phone: .systemGroupedBackground)
    static let raised = surface(Paper.raised, phone: .secondarySystemGroupedBackground)
    static let line = surface(Paper.line, phone: .separator)
    static let lineStrong = Color(uiColor: .tertiaryLabel)
    static let hover = surface(Paper.hover, phone: .tertiarySystemFill)
    static let field = surface(Paper.field, phone: .tertiarySystemFill)
    static let cardRadius = 14.0
    static let icon = 34.0
    static let side = 20.0
    static let gap = 12.0
    static let card = 240.0
    static let row = 9.0
    private static func surface(_ own: Color, phone: UIColor) -> Color {
        let own = UIColor(own)
        return Color(uiColor: UIColor { $0.userInterfaceIdiom == .pad ? own.resolvedColor(with: $0) : phone.resolvedColor(with: $0) })
    }
    #endif
    static let text = Color.primary
    static let textSoft = Color.secondary
    static let textFaint = Color.secondary
}

extension Color {
    init(light: UInt32, dark: UInt32) {
        func one(_ v: UInt32) -> PlatformColor { PlatformColor(red: CGFloat(v >> 16 & 255) / 255, green: CGFloat(v >> 8 & 255) / 255, blue: CGFloat(v & 255) / 255, alpha: 1) }
        #if os(macOS)
        self.init(nsColor: NSColor(name: nil) { $0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? one(dark) : one(light) })
        #else
        self.init(uiColor: UIColor { $0.userInterfaceStyle == .dark ? one(dark) : one(light) })
        #endif
    }
}
extension RGB {
    /// How bright it looks, from 0 to 1.
    var light: Double {
        func part(_ v: UInt16) -> Double { let c = Double(v) / 255; return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4) }
        return 0.2126 * part(red) + 0.7152 * part(green) + 0.0722 * part(blue)
    }
    func times(_ f: Double) -> Color { Color(.sRGB, red: Double(red) / 255 * f, green: Double(green) / 255 * f, blue: Double(blue) / 255 * f) }
}
#if os(macOS)
/// The Mac's own sizes are made for dense tools: 13, 12 and 10 points. Here everything is a step larger.
extension Font {
    static let body = Font.system(size: 14)
    static let callout = Font.system(size: 13)
    static let subheadline = Font.system(size: 13)
    static let caption = Font.system(size: 12)
    static let caption2 = Font.system(size: 11)
    static let headline = Font.system(size: 15, weight: .semibold)
    static let title3 = Font.system(size: 18)
    static let title2 = Font.system(size: 22)
    static let title = Font.system(size: 26)
}
#endif
extension View {
    /// What a window or sheet hands down to everything in it.
    func roomy() -> some View {
        #if os(macOS)
        font(.body).controlSize(.large).environment(\.defaultMinListRowHeight, 38)
        #else
        self
        #endif
    }
}
private struct OnAccentKey: EnvironmentKey { static let defaultValue = Look.onAccent }
private struct FillKey: EnvironmentKey { static let defaultValue = Fill(color: Look.fill, ink: Look.onFill) }
struct Fill { let color: Color; let ink: Color }
extension EnvironmentValues {
    var onAccent: Color {
        get { self[OnAccentKey.self] }
        set { self[OnAccentKey.self] = newValue }
    }
    var fill: Fill {
        get { self[FillKey.self] }
        set { self[FillKey.self] = newValue }
    }
}
extension View {
    /// The accent that the user chose. The one of the design comes from the assets, which lets the system keep the
    /// symbols in its bars black or white.
    func accented(_ p: Preferences) -> some View {
        let own = p.accent.isEmpty ? nil : RGB(p.accent)
        let ink = own.map { $0.light > 0.2 ? Color.black : .white }
        return tint(own?.color).buttonBorderShape(.control).environment(\.onAccent, ink ?? Look.onAccent).environment(\.fill, .init(color: own?.color ?? Look.fill, ink: ink ?? Look.onFill))
    }
    func chosenAppearance(_ p: Preferences) -> some View { preferredColorScheme(p.appearance == .system ? nil : p.appearance == .dark ? .dark : .light) }
    func raised() -> some View {
        let shape = RoundedRectangle(cornerRadius: Look.cardRadius, style: .continuous)
        return background(Look.raised, in: shape).overlay { shape.strokeBorder(Look.line).allowsHitTesting(false) }
    }
    /// A surface above everything else: solid, so that what is behind it does not shine through the words.
    func floating(_ radius: Double = 12) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        return background(Look.raised, in: shape).overlay { shape.strokeBorder(Look.line).allowsHitTesting(false) }.shadow(color: .black.opacity(0.24), radius: 18, y: 8)
    }
}

struct PrimaryButton: PrimitiveButtonStyle {
    @Environment(\.fill) private var fill
    @Environment(\.isEnabled) private var isEnabled
    /// The system takes the accent away from windows in the background.
    @Environment(\.appearsActive) private var isActive
    func makeBody(configuration: Configuration) -> some View {
        Button(role: configuration.role, action: configuration.trigger) {
            if isEnabled && isActive { configuration.label.foregroundStyle(fill.ink) } else { configuration.label }
        }
        .buttonStyle(.borderedProminent).buttonBorderShape(.control).tint(fill.color)
    }
}
extension PrimitiveButtonStyle where Self == PrimaryButton { static var primary: PrimaryButton { .init() } }
extension ButtonBorderShape {
    #if os(macOS)
    static let control = ButtonBorderShape.roundedRectangle(radius: 7)
    #else
    static let control = ButtonBorderShape.roundedRectangle(radius: 10)
    #endif
}
#if os(macOS)
private let fieldHeight = 34.0
private let tabSize = ControlSize.large
private let boxPadding = 20.0
private let tilePadding = 18.0
#else
private let fieldHeight = 36.0
/// The large one is as high as a title on an iPad.
private let tabSize = ControlSize.regular
private let boxPadding = 16.0
private let tilePadding = 14.0
#endif

enum Tone {
    case none, ok, warn, bad, info
    var ink: Color {
        switch self {
        case .none: Look.textSoft
        case .ok: Look.ok
        case .warn: Look.warn
        case .bad: Look.bad
        case .info: Look.info
        }
    }
    var soft: Color {
        switch self {
        case .none: Look.hover
        case .ok: Look.okSoft
        case .warn: Look.warnSoft
        case .bad: Look.badSoft
        case .info: Look.infoSoft
        }
    }
    init(_ share: Double, warn: Double, bad: Double) { self = share >= bad ? .bad : share >= warn ? .warn : .none }
}

struct Chip: View {
    let text: String
    var symbol: String?
    var tone = Tone.none
    init(_ text: String, symbol: String? = nil, tone: Tone = .none) { (self.text, self.symbol, self.tone) = (text, symbol, tone) }
    var body: some View {
        HStack(spacing: 4) { if let symbol { Image(systemName: symbol).imageScale(.small) }; Text(text).lineLimit(1) }
            .font(.caption.weight(.medium)).padding(.horizontal, 8).padding(.vertical, 3)
            .foregroundStyle(tone.ink).background(tone.soft, in: .capsule)
    }
}
struct ToneDot: View {
    let tone: Tone
    var body: some View { Circle().fill(tone == .none ? Look.lineStrong : tone.ink).frame(width: 8, height: 8).accessibilityHidden(true) }
}

struct Note<Action: View>: View {
    let text: String
    let symbol: String
    let tone: Tone
    let action: Action
    init(_ text: String, symbol: String = "exclamationmark.circle", tone: Tone = .none, @ViewBuilder action: () -> Action) { (self.text, self.symbol, self.tone, self.action) = (text, symbol, tone, action()) }
    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: symbol).foregroundStyle(tone.ink)
            Text(text).foregroundStyle(Look.text).textSelection(.enabled).fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
            action
        }
        .font(.callout).padding(12).background(tone.soft, in: .rect(cornerRadius: Look.Radius.medium))
    }
}
extension Note where Action == EmptyView {
    init(_ text: String, symbol: String = "exclamationmark.circle", tone: Tone = .none) { self.init(text, symbol: symbol, tone: tone) { EmptyView() } }
}

struct Box<Extra: View, Content: View>: View {
    let title: String
    let extra: Extra
    let content: Content
    init(_ title: String, @ViewBuilder content: () -> Content, @ViewBuilder extra: () -> Extra) { (self.title, self.extra, self.content) = (title, extra(), content()) }
    var body: some View {
        VStack(alignment: .leading, spacing: Look.gap) {
            HStack(spacing: 10) {
                Text(title).font(.headline).lineLimit(1).layoutPriority(1).accessibilityAddTraits(.isHeader)
                Spacer(minLength: 0)
                extra.font(.callout).foregroundStyle(Look.textFaint)
            }
            content
        }
        .padding(boxPadding).frame(maxWidth: .infinity, alignment: .topLeading).raised()
    }
}
extension Box where Extra == EmptyView {
    init(_ title: String, @ViewBuilder content: () -> Content) { self.init(title, content: content) { EmptyView() } }
}

struct Meter: View {
    let share: Double
    let label: String
    var warn = 80.0
    var bad = 92.0
    var body: some View {
        let tone = Tone(share, warn: warn, bad: bad), p = min(100, max(0, share))
        Capsule().fill(Look.hover).frame(height: 6)
            .overlay(alignment: .leading) { GeometryReader { g in Capsule().fill(tone == .none ? Look.chart1 : tone.ink).frame(width: p == 0 ? 0 : max(4, g.size.width * p / 100)) } }
            .accessibilityElement().accessibilityLabel(label).accessibilityValue(Words.percent(p))
    }
}
struct Tile: View {
    let name: String
    let value: String
    var detail = ""
    var tone = Tone.none
    var meter: Meter?
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(name).font(.callout).foregroundStyle(Look.textSoft).lineLimit(1)
                Spacer(minLength: 0)
                if tone != .none { Image(systemName: "exclamationmark.triangle.fill").font(.caption).foregroundStyle(tone.ink).accessibilityLabel(tone == .bad ? "Needs attention" : "Getting high") }
            }
            Text(value).font(.title2.weight(.semibold)).monospacedDigit().lineLimit(1).minimumScaleFactor(0.6)
            if let meter { meter.accessibilityHidden(true) }
            if !detail.isEmpty { Text(detail).font(.caption).foregroundStyle(Look.textFaint).monospacedDigit().lineLimit(meter == nil ? 2 : 1).minimumScaleFactor(0.8) }
        }
        .padding(tilePadding).frame(maxWidth: .infinity, minHeight: tilePadding * 2 + 84, alignment: .topLeading).raised()
        .accessibilityElement(children: .combine)
    }
}
struct Columns<Content: View>: View {
    /// Five next to each other fit on a page of ordinary width.
    var least = 142.0
    @ViewBuilder let content: Content
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        // A phone is narrower than the wide columns.
        let columns: GridItem.Size = size == .compact && least > 320 ? .flexible() : .adaptive(minimum: least)
        LazyVGrid(columns: [.init(columns, spacing: Look.gap, alignment: .top)], alignment: .leading, spacing: Look.gap) { content }
    }
}

struct PageTabs<T: Hashable>: View {
    let all: [(T, String)]
    @Binding var chosen: T
    var body: some View {
        let picker = Picker("Page", selection: $chosen) { ForEach(all, id: \.0) { Text($0.1).tag($0.0) } }.pickerStyle(.segmented).labelsHidden().controlSize(tabSize)
        // Six names next to each other are cut off on a phone. There they are buttons in a row that
        // can be pushed sideways: on the system's own control a push sideways chooses another one.
        ViewThatFits(in: .horizontal) {
            picker.frame(maxWidth: 760).padding(.horizontal, Look.side)
            ScrollViewReader { proxy in
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 4) {
                        ForEach(all, id: \.0) { page, name in
                            let on = page == chosen
                            Button { chosen = page } label: {
                                Text(name).font(.subheadline.weight(on ? .semibold : .regular)).foregroundStyle(on ? Look.text : Look.textSoft)
                                    .padding(.horizontal, 14).frame(minHeight: 36).background(on ? AnyShapeStyle(.fill.secondary) : AnyShapeStyle(.clear), in: .capsule)
                                    .frame(minHeight: 44).contentShape(.rect)
                            }
                            .buttonStyle(.plain).accessibilityAddTraits(on ? .isSelected : []).id(page)
                        }
                    }
                    .padding(.horizontal, 16)
                }
                .onChange(of: chosen, initial: true) { withAnimation { proxy.scrollTo(chosen, anchor: .center) } }
            }
        }
        .padding(.vertical, 10)
    }
}
struct FilterField: View {
    var prompt = "Search"
    @Binding var text: String
    var submit: () -> Void = {}
    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(Look.textFaint)
            TextField(prompt, text: $text).textFieldStyle(.plain).plainTyping().onSubmit(submit).accessibilityIdentifier("search")
            if !text.isEmpty { Button { text = "" } label: { Image(systemName: "xmark.circle.fill") }.buttonStyle(.plain).foregroundStyle(Look.textFaint).accessibilityLabel("Clear") }
        }
        .fieldBox()
    }
}
extension View {
    func fieldBox() -> some View {
        let shape = RoundedRectangle(cornerRadius: fieldHeight * 0.26, style: .continuous)
        return padding(.horizontal, 10).frame(height: fieldHeight).background(Look.field, in: shape).overlay { shape.strokeBorder(Look.line).allowsHitTesting(false) }
    }
}
struct KindMark: View {
    let symbol: String
    var tone = Tone.none
    var size = 36.0
    var body: some View {
        Image(systemName: symbol).font(.system(size: size * 0.44, weight: .medium)).foregroundStyle(tone.ink).frame(width: size, height: size)
            .background(tone.soft, in: .rect(cornerRadius: size * 0.28)).accessibilityHidden(true)
    }
}
struct Page<Content: View>: View {
    @ViewBuilder let content: Content
    var body: some View {
        ScrollView { VStack(alignment: .leading, spacing: Look.gap + 4) { content }.padding(.horizontal, Look.side).padding(.vertical, 20).frame(maxWidth: 1400, alignment: .leading).frame(maxWidth: .infinity) }
    }
}
struct Loading: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View { VStack(spacing: 10) { ProgressView(); Text(text).foregroundStyle(Look.textSoft) }.frame(maxWidth: .infinity, minHeight: 260) }
}
