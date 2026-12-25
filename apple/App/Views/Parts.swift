import AppLogic
import SwiftUI

struct SheetFrame<Content: View>: View {
    struct Act {
        let title: String
        var isEnabled = true
        var key = KeyboardShortcut.defaultAction
        let run: () -> Void
    }
    let title: String
    let close: Act
    var also: Act?
    var confirm: Act?
    @ViewBuilder let content: Content
    var body: some View {
        framed.overlay(alignment: .bottom) { Messages() }.roomy()
    }
    #if os(macOS)
    // The sheet of a navigation stack indents its title, and rules off its buttons with a bright line.
    private var framed: some View {
        VStack(spacing: 0) {
            Text(title).font(.title3.weight(.semibold)).lineLimit(1).accessibilityAddTraits(.isHeader)
                .padding(.horizontal, 24).padding(.top, 22).padding(.bottom, 8).frame(maxWidth: .infinity, alignment: .leading)
            content.scrollContentBackground(.hidden).frame(maxWidth: .infinity, maxHeight: .infinity)
            Divider()
            HStack(spacing: 8) {
                Spacer()
                button(close, .cancelAction)
                if let also { Button(also.title, action: also.run).disabled(!also.isEnabled) }
                if let confirm { button(confirm, confirm.key).buttonStyle(.primary) }
            }
            .padding(.horizontal, 24).padding(.vertical, 16)
        }
    }
    private func button(_ a: Act, _ key: KeyboardShortcut) -> some View { Button(a.title, action: a.run).keyboardShortcut(key).disabled(!a.isEnabled) }
    #else
    private var framed: some View {
        NavigationStack {
            content.formButtons().listSectionSpacing(.compact)
                .safeAreaBar(edge: .bottom) {
                    if let also, also.isEnabled {
                        Button(action: also.run) { Text(also.title).fontWeight(.semibold).frame(maxWidth: .infinity) }
                            .buttonStyle(.primary).controlSize(.large).padding(.horizontal, 20).padding(.vertical, 10)
                    }
                }
                .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: confirm == nil && close.title == "Done" ? .confirmationAction : .cancellationAction) { Button(close.title, action: close.run) }
                    if let confirm {
                        ToolbarItem(placement: .confirmationAction) {
                            Button(confirm.title, action: confirm.run).disabled(!confirm.isEnabled).keyboardShortcut(confirm.key)
                        }
                    }
                }
        }
        // A sheet takes over the style of the page that opened it.
        .buttonStyle(.automatic)
    }
    #endif
}

struct Editor<Content: View>: View {
    let title: String
    var save = "Save"
    var canSave = true
    var width = 580.0
    var height = 640.0
    var also: SheetFrame<GroupedForm<Content>>.Act?
    /// Returns false to stay open.
    let action: () -> Bool
    @ViewBuilder let content: Content
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SheetFrame(title: title, close: .init(title: "Cancel") { dismiss() }, also: also, confirm: .init(title: save, isEnabled: canSave) { if action() { dismiss() } }) {
            GroupedForm { content }
        }
        #if os(macOS)
        .frame(width: width, height: height)
        #endif
    }
}

struct Panel<Content: View>: View {
    let title: String
    var width = 620.0
    var height = 640.0
    var close = "Done"
    @ViewBuilder let content: Content
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        SheetFrame(title: title, close: .init(title: close) { dismiss() }) { content }
        #if os(macOS)
        .frame(width: width, height: height)
        #endif
    }
}
struct Hint: View {
    private let text: String
    init(_ text: String) { self.text = text }
    var body: some View { if !text.isEmpty { Text(text).foregroundStyle(Look.textSoft) } }
}
struct GroupedForm<Content: View>: View {
    @ViewBuilder let content: Content
    var body: some View { Form { content }.formStyle(.grouped) }
}
extension View {
    /// Plain words in the rows of a form, as in the Settings app. Without a style of their own, all buttons of a
    /// row would run at once.
    func formButtons() -> some View {
        #if os(iOS)
        buttonStyle(.borderless)
        #else
        self
        #endif
    }
}

struct MoreOptions<Content: View>: View {
    var isUsed = false
    @ViewBuilder let content: Content
    @State private var chosen: Bool?
    var body: some View {
        let isOpen = chosen ?? isUsed
        Section {
            Button { withAnimation(.snappy) { chosen = !isOpen } } label: {
                HStack { Text(isOpen ? "Show Less" : "Show More"); Spacer(); Turned(isOpen: isOpen, closed: "chevron.down", by: 180) }.foregroundStyle(.tint).contentShape(.rect)
            }
            .buttonStyle(.plain).accessibilityIdentifier("show-more")
        }
        if isOpen { content }
    }
}
struct Fold<Content: View>: View {
    let title: String
    let symbol: String
    let summary: String
    let color: Color?
    let content: Content
    @State private var isOpen = false
    init(_ title: String, symbol: String, summary: String = "", color: Color? = nil, @ViewBuilder content: () -> Content) { (self.title, self.symbol, self.summary, self.color, self.content) = (title, symbol, summary, color, content()) }
    var body: some View {
        Button { withAnimation(.snappy) { isOpen.toggle() } } label: {
            HStack(spacing: 10) {
                Image(systemName: symbol).foregroundStyle(color.map(AnyShapeStyle.init) ?? AnyShapeStyle(.tint)).frame(width: 24)
                Text(title).layoutPriority(1)
                Spacer(minLength: 12)
                if !isOpen { Text(summary).foregroundStyle(Look.textSoft).lineLimit(1) }
                Turned(isOpen: isOpen, closed: "chevron.right", by: 90)
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain).accessibilityValue(isOpen ? "Open" : "Closed").accessibilityIdentifier("fold-\(title)")
        if isOpen { content }
    }
}
private struct Turned: View {
    let isOpen: Bool
    let closed: String
    let by: Double
    var body: some View { Image(systemName: closed).font(.caption.weight(.semibold)).foregroundStyle(Look.textFaint).rotationEffect(.degrees(isOpen ? by : 0)).accessibilityHidden(true) }
}
struct ColorRow: View {
    let title: String
    @Binding var color: String?
    var body: some View {
        LabeledContent(title) {
            HStack(spacing: 7) {
                dot("None", nil)
                ForEach(colorChoices, id: \.1) { dot($0.0, $0.1) }
            }
        }
    }
    private func dot(_ name: String, _ c: String?) -> some View {
        Button { color = c } label: {
            Circle().fill(c.map { Color(hex: $0) } ?? Look.hover).frame(width: 20, height: 20)
                .overlay { if c == nil { Image(systemName: "xmark").font(.system(size: 8, weight: .bold)).foregroundStyle(Look.textSoft) } }
                .overlay { if color == c { Circle().strokeBorder(.primary, lineWidth: 2) } }
        }
        .buttonStyle(.plain).accessibilityLabel(name).accessibilityAddTraits(color == c ? .isSelected : [])
    }
}

extension Binding where Value == String? {
    /// Empty text means: not set.
    var text: Binding<String> { .init(get: { wrappedValue ?? "" }, set: { wrappedValue = $0.isEmpty ? nil : $0 }) }
}
extension Binding where Value == UInt16? {
    var text: Binding<String> { .init(get: { wrappedValue.map(String.init) ?? "" }, set: { wrappedValue = UInt16($0) }) }
}
extension Binding where Value == UInt32? {
    var text: Binding<String> { .init(get: { wrappedValue.map(String.init) ?? "" }, set: { wrappedValue = UInt32($0) }) }
}

/// The name in front of a field of a form. The Mac shows it by itself; iOS only as a prompt, which is gone
/// as soon as there is another prompt or a text.
private struct Named<Field: View>: View {
    let title: String
    var isTall = false
    @ViewBuilder let field: Field
    var body: some View {
        #if os(iOS)
        if isTall {
            VStack(alignment: .leading, spacing: 6) { Text(title).font(.callout).foregroundStyle(Look.textSoft).accessibilityHidden(true); field.accessibilityLabel(title) }
        } else {
            HStack(spacing: 12) { Text(title).accessibilityHidden(true); field.multilineTextAlignment(.trailing).accessibilityLabel(title) }
        }
        #else
        field
        #endif
    }
}
struct FormField: View {
    private let title: String
    private let isTall: Bool
    private let field: TextField<Text>
    init(_ title: String, text: Binding<String>, prompt: Text? = nil, axis: Axis = .horizontal) {
        (self.title, isTall) = (title, axis == .vertical)
        #if os(iOS)
        // Without one, the name would stand there twice.
        let prompt = prompt ?? Text(verbatim: "")
        #endif
        field = TextField(title, text: text, prompt: prompt, axis: axis)
    }
    init<F: ParseableFormatStyle>(_ title: String, value: Binding<F.FormatInput>, format: F) where F.FormatOutput == String {
        (self.title, isTall) = (title, false)
        field = TextField(title, value: value, format: format)
    }
    var body: some View { Named(title: title, isTall: isTall) { field } }
}

struct SecretField: View {
    let title: String
    @Binding var text: String
    var prompt = ""
    @State private var shown = false
    var body: some View {
        HStack {
            Named(title: title) {
                Group {
                    if shown { TextField(title, text: $text, prompt: Text(prompt)) } else { SecureField(title, text: $text, prompt: Text(prompt)) }
                }
                .plainTyping()
            }
            Button { shown.toggle() } label: { Image(systemName: shown ? "eye.slash" : "eye") }
                .buttonStyle(.borderless).accessibilityLabel(shown ? "Hide" : "Show")
        }
    }
}

extension View {
    func plainTyping() -> some View {
        autocorrectionDisabled()
            #if os(iOS)
            .textInputAutocapitalization(.never)
            #endif
    }
    /// For menus that are only a symbol. With a border, the Mac draws them grey as if the window were inactive.
    func iconMenu() -> some View { menuStyle(.button).buttonStyle(.borderless).menuIndicator(.hidden).fixedSize() }
    func numberKeys() -> some View {
        #if os(iOS)
        keyboardType(.numberPad)
        #else
        self
        #endif
    }
}

struct Dots: View {
    var body: some View {
        #if os(iOS)
        Image(systemName: "ellipsis").frame(width: 44, height: 44).contentShape(.rect)
        #else
        Image(systemName: "ellipsis")
        #endif
    }
}

struct Nothing: View {
    let title: String
    let symbol: String
    let text: String
    var button: String?
    var action: () -> Void = {}
    var body: some View {
        ContentUnavailableView {
            Label(title, systemImage: symbol)
        } description: { Text(text).frame(maxWidth: 440) } actions: { if let button { Button(button, action: action).buttonStyle(.primary) } }
        // Otherwise the Mac centres the bar above it as well.
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct VaultPicker: View {
    @Environment(AppModel.self) private var app
    @Binding var vault: String
    var body: some View {
        let open = app.library.vaults.filter { app.library.canEdit($0.id) }
        if open.count > 1 {
            Picker("Vault", selection: $vault) { ForEach(open, id: \.id) { Text($0.title).tag($0.id) } }
        }
    }
}
extension Vault { var title: String { kind == .shared ? name : "Personal" } }

struct Dot: View {
    let dot: SessionDot
    var body: some View {
        let c: Color? = switch dot {
        case .none: nil
        case .busy: Look.info
        case .unread: Look.textFaint
        case .needsInput: Look.warn
        case .failed: Look.bad
        }
        if let c { Circle().fill(c).frame(width: 7, height: 7).accessibilityLabel(dot == .needsInput ? "Needs input" : dot == .failed ? "Failed" : dot == .busy ? "Busy" : "New output") }
    }
}

/// A rounded square in a full colour, with something white on it. Light colours get darker until that can be seen.
struct Badge<Content: View>: View {
    /// `#RRGGBB`
    let color: String
    let size: Double
    @ViewBuilder let content: Content
    var body: some View {
        let c = RGB(color), fill = c.times(min(1, pow(0.28 / max(c.light, 0.01), 1 / 2.2))), shape = RoundedRectangle(cornerRadius: size * 0.27, style: .continuous)
        content.font(.system(size: size * 0.44, weight: .semibold, design: .rounded)).foregroundStyle(.white).frame(width: size, height: size)
            .background(fill, in: shape).accessibilityHidden(true)
    }
}
/// The colour of the host's system with a plain symbol or letters; no logos, as those belong to others.
struct HostIcon: View {
    let host: SavedHost
    var size = Look.icon
    var color: String?
    var body: some View {
        let system = Self.systems[host.icon ?? ""]
        Badge(color: color ?? host.settings.colorTag ?? system?.color ?? "#5D6480", size: size) {
            if host.settings.protocol == .serial || host.serialDevice != nil { Image(systemName: "cable.connector") }
            else if let mark = system?.mark { if mark.count == 2 { Text(mark) } else { Image(systemName: mark) } }
            else { Image(systemName: "server.rack") }
        }
    }
    /// The same as in `web/src/screens/parts.tsx`.
    private static let systems: [String: (mark: String, color: String)] = [
        "ubuntu": ("point.3.filled.connected.trianglepath.dotted", "#E95420"), "debian": ("hurricane", "#C70A4B"), "raspbian": ("leaf.fill", "#C51A4A"),
        "alpine": ("mountain.2.fill", "#0D6C91"), "arch": ("triangle.fill", "#1583BD"), "manjaro": ("Mj", "#1E9A58"), "fedora": ("infinity", "#3C6EB4"),
        "centos": ("asterisk", "#8E3F97"), "rhel": ("hat.widebrim.fill", "#D9150B"), "rocky": ("mountain.2.fill", "#0E9668"), "almalinux": ("Am", "#1F5FC4"),
        "opensuse": ("lizard.fill", "#4C9A1F"), "sles": ("lizard.fill", "#0A8A5F"), "amzn": ("cloud.fill", "#D2700A"), "nixos": ("snowflake", "#4C74C4"),
        "gentoo": ("Ge", "#6A5BAE"), "kali": ("Ka", "#2A5BD7"), "freebsd": ("flame.fill", "#B02A27"), "openbsd": ("fish.fill", "#A67C0C"),
        "netbsd": ("flag.fill", "#D9580C"), "macos": ("laptopcomputer", "#5E6470"), "darwin": ("laptopcomputer", "#5E6470"), "windows": ("square.grid.2x2.fill", "#0078D4"),
        "linux": ("bird.fill", "#3D4459"), "cisco": ("network", "#0A7FB0"), "mikrotik": ("wifi.router.fill", "#465063"),
    ]
}
extension EnvironmentValues {
    @Entry var isOverCard = false
}
private struct PressCard: ViewModifier {
    @State private var isOver = false
    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: Look.cardRadius, style: .continuous)
        content.environment(\.isOverCard, isOver).background(isOver ? Look.hover : Look.raised, in: shape)
            .overlay { shape.strokeBorder(Look.line).allowsHitTesting(false) }
            .contentShape(shape).hoverEffectOnPad()
            #if os(macOS)
            .onHover { isOver = $0 }.animation(.easeOut(duration: 0.12), value: isOver)
            #endif
    }
}
struct FilesButton: View {
    let host: HostEntry
    let press: () -> Void
    @Environment(\.isOverCard) private var isOver
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        if size != .compact, [nil, .ssh, .mosh].contains(host.value.settings.protocol) {
            Button(action: press) { Image(systemName: "folder").foregroundStyle(isOver ? Look.text : Look.textFaint).frame(width: 22, height: 28).contentShape(.rect) }
                .buttonStyle(.plain).help("Browse files (SFTP)").accessibilityLabel("Files of \(host.value.title)")
        }
    }
}
struct CardMenu<Items: View>: View {
    let name: String
    @ViewBuilder let items: Items
    @Environment(\.isOverCard) private var isOver
    @Environment(\.horizontalSizeClass) private var size
    var body: some View {
        #if os(macOS)
        // Always there for VoiceOver and the keyboard.
        Menu { items } label: { Dots() }.iconMenu().opacity(isOver ? 1 : 0).accessibilityLabel("More for \(name)")
        #else
        // On a phone, a long press opens the same menu.
        if size != .compact { Menu { items } label: { Dots().foregroundStyle(Look.textFaint) }.iconMenu().padding(.vertical, -10).padding(.trailing, -8).accessibilityLabel("More for \(name)") }
        #endif
    }
}
struct ItemCard<Mark: View, Extra: View, Items: View>: View {
    let title: String
    let detail: String
    var isCode = false
    let press: () -> Void
    @ViewBuilder let mark: Mark
    @ViewBuilder let extra: Extra
    @ViewBuilder let items: Items
    var body: some View {
        HStack(spacing: 12) {
            HStack(spacing: 12) {
                mark
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).fontWeight(.semibold).lineLimit(1)
                    if !detail.isEmpty { Text(detail).font(isCode ? .caption.monospaced() : .callout).foregroundStyle(Look.textSoft).lineLimit(1) }
                }
                Spacer(minLength: 0)
            }
            .actsAsButton(press)
            CardMenu(name: title) { items }
            extra
        }
        .padding(Look.gap).frame(maxWidth: .infinity, alignment: .leading).pressCard()
        .onTapGesture(perform: press).contextMenu { items }
    }
}
struct Cards<Content: View>: View {
    var least = Look.card
    @ViewBuilder let content: Content
    var body: some View { LazyVGrid(columns: [.init(.adaptive(minimum: least), spacing: Look.gap)], spacing: Look.gap) { content } }
}
struct Heading<Extra: View>: View {
    let title: String
    let count: Int?
    let extra: Extra
    init(_ title: String, _ count: Int? = nil, @ViewBuilder extra: () -> Extra) { (self.title, self.count, self.extra) = (title, count, extra()) }
    var body: some View {
        HStack(spacing: 8) {
            HStack(spacing: 8) {
                Text(title).font(.headline)
                if let count { Text("\(count)").font(.callout).monospacedDigit().foregroundStyle(Look.textFaint).accessibilityHidden(true) }
            }
            .accessibilityElement(children: .combine).accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            extra
        }
        .frame(minHeight: 26).padding(.top, 10)
    }
}
extension Heading where Extra == EmptyView {
    init(_ title: String, _ count: Int? = nil) { self.init(title, count) { EmptyView() } }
}

extension View {
    func pressCard() -> some View { modifier(PressCard()) }
    func onPaper() -> some View {
        scrollContentBackground(.hidden)
            #if os(macOS)
            .listStyle(.inset)
            #endif
    }
    @ViewBuilder func hoverEffectOnPad() -> some View {
        #if os(iOS)
        hoverEffect(.highlight)
        #else
        self
        #endif
    }
}

struct Flow: Layout {
    var spacing = 6.0
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { place(proposal.width ?? .infinity, subviews).size }
    func placeSubviews(in b: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (v, p) in zip(subviews, place(b.width, subviews).points) { v.place(at: .init(x: b.minX + p.x, y: b.minY + p.y), proposal: .unspecified) }
    }
    private func place(_ width: CGFloat, _ views: Subviews) -> (points: [CGPoint], size: CGSize) {
        var points: [CGPoint] = []
        var (x, y, line, widest) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
        for v in views {
            let s = v.sizeThatFits(.unspecified)
            if x > 0, x + s.width > width { (x, y, line) = (0, y + line + spacing, 0) }
            points.append(.init(x: x, y: y))
            x += s.width + spacing
            (line, widest) = (max(line, s.height), max(widest, x - spacing))
        }
        return (points, .init(width: widest, height: y + line))
    }
}

struct TagLabel: View {
    let text: String
    var on = false
    @Environment(\.onAccent) private var onAccent
    var body: some View {
        Text(text).font(.caption.weight(.medium)).padding(.horizontal, 9).padding(.vertical, 4)
            .background(on ? AnyShapeStyle(.tint) : AnyShapeStyle(Look.hover), in: .capsule)
            .foregroundStyle(on ? onAccent : Look.textSoft)
    }
}

extension UInt64 { var bytes: String { ByteCountFormatter.string(fromByteCount: Int64(clamping: self), countStyle: .file) } }
extension Int64 { var date: Date { Date(timeIntervalSince1970: Double(self)) } }

struct WorkButton<L: View>: View {
    var role: ButtonRole?
    let work: () async throws -> Void
    @ViewBuilder let label: L
    @Environment(AppModel.self) private var app
    @State private var busy = false
    var body: some View {
        Button(role: role) {
            busy = true
            Task {
                do { try await work() } catch { app.report(error) }
                busy = false
            }
        } label: { HStack { label; if busy { ProgressView().controlSize(.small) } } }
        .disabled(busy)
    }
}
extension WorkButton where L == Text {
    init(_ title: String, role: ButtonRole? = nil, work: @escaping () async throws -> Void) { self.init(role: role, work: work) { Text(title) } }
}

extension View {
    /// For what is not a `Button`, because it can also be dragged: a tap gesture alone does nothing for VoiceOver and Voice Control.
    func actsAsButton(_ action: @escaping () -> Void) -> some View {
        accessibilityElement(children: .combine).accessibilityAddTraits(.isButton).accessibilityAction(.default, action)
    }
}
