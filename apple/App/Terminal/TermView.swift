import AppLogic
import SwiftTerm
import SwiftUI

final class TermView: SwiftTerm.TerminalView, TerminalSurface, TerminalViewDelegate {
    private nonisolated(unsafe) weak var session: Session?
    private var applied: Applied?
    private struct Applied: Equatable { var look: TerminalLook; var preferences: AppLogic.Preferences; var fontSize: Double }
    /// Fits a terminal whose size somebody else decides.
    var fixedSize: PtySize?
    var onPasteFiles: (([URL]) -> Void)?
    var confirmPaste: ((String) -> Void)?

    init(_ s: Session?) {
        session = s
        super.init(frame: .init(x: 0, y: 0, width: 640, height: 400))
        terminalDelegate = self
        // Falls back to drawing with the processor where there is no graphics chip.
        try? setUseMetal(true)
        #if os(iOS)
        smartQuotesType = .no
        installGestures()
        // A log can be selected and copied, but there is nothing to type to.
        if s == nil { (inputView, inputAccessoryView) = (UIView(), nil) }
        #endif
        guard let s else { return }
        s.surface = self
        s.output.attach { [weak self] d in self?.feed(byteArray: [UInt8](d)[...]) }
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    func apply(_ look: TerminalLook, _ p: AppLogic.Preferences, fontSize: Double? = nil) {
        let new = Applied(look: look, preferences: p, fontSize: fontSize ?? look.fontSize)
        guard new != applied else { return }
        let old = applied
        applied = new
        if old?.look.fontName != look.fontName || old?.fontSize != new.fontSize { font = Fonts.font(look.fontName, size: new.fontSize) }
        if old?.look.theme != look.theme {
            let t = look.theme
            installColors(t.ansi.map { let c = RGB($0); return SwiftTerm.Color(red8: c.red, green8: c.green, blue8: c.blue) })
            nativeForegroundColor = RGB(t.foreground).platform
            nativeBackgroundColor = RGB(t.background).platform
            caretColor = RGB(t.cursor).platform
            caretTextColor = RGB(t.background).platform
            selectedTextBackgroundColor = RGB(t.selection).platform
            #if os(iOS)
            keyboardAppearance = t.isDark ? .dark : .light
            #endif
        }
        if old?.look.cursor != look.cursor || old?.preferences.cursorBlinks != p.cursorBlinks { setCursorStyle(Self.cursor(look.cursor, blinks: p.cursorBlinks)) }
        #if os(iOS)
        updateBar(look, p)
        #endif
        guard old?.preferences != p else { return }
        if old?.preferences.lineLimit != p.lineLimit { changeScrollback(p.lineLimit) }
        #if os(macOS)
        backgroundOpacity = p.opacity
        allowMouseReporting = true
        #endif
        useBrightColors = p.brightBold
        minimumContrastRatio = p.minimumContrast
        optionAsMetaKey = p.optionIsMeta
        backspaceSendsControlH = p.backspaceSendsH
        copyOnSelect = p.copyOnSelect ? .clipboard : .off
        linkReporting = .implicit
        bellStyle = switch p.bell {
        case .none: .none
        case .sound: .sound
        case .flash: .visual
        case .both: .soundAndVisual
        }
    }
    private static func cursor(_ c: AppLogic.CursorStyle, blinks: Bool) -> SwiftTerm.CursorStyle {
        switch c {
        case .block: blinks ? .blinkBlock : .steadyBlock
        case .bar: blinks ? .blinkBar : .steadyBar
        case .underline: blinks ? .blinkUnderline : .steadyUnderline
        }
    }

    #if os(macOS)
    // SwiftTerm follows the mouse across the whole window, also where search or a question lies on top of it.
    private var isCovered: Bool {
        guard let window, let root = window.contentView else { return false }
        let point = window.mouseLocationOutsideOfEventStream
        guard bounds.contains(convert(point, from: nil)), let hit = root.hitTest(root.superview?.convert(point, from: nil) ?? point) else { return false }
        return !hit.isDescendant(of: self)
    }
    override func pointerCursor(modifiers: NSEvent.ModifierFlags) -> NSCursor { isCovered ? .arrow : super.pointerCursor(modifiers: modifiers) }
    override func pointerShowsHand(overLink link: String, isExplicit: Bool) -> Bool { !isCovered && super.pointerShowsHand(overLink: link, isExplicit: isExplicit) }
    #endif

    var size: PtySize {
        guard let d = terminalInputStateSnapshot()?.dimensions else { return .init(cols: 80, rows: 24, pixelWidth: 0, pixelHeight: 0) }
        return .init(cols: UInt16(clamping: d.cols), rows: UInt16(clamping: d.rows), pixelWidth: UInt16(clamping: Int(bounds.width)), pixelHeight: UInt16(clamping: Int(bounds.height)))
    }
    var applicationCursor: Bool { terminalInputStateSnapshot()?.applicationCursor ?? false }
    var bracketedPaste: Bool { terminalInputStateSnapshot()?.bracketedPasteMode ?? false }
    var visibleText: String {
        let rows = visibleRowsText(0..<Int(size.rows))
        return rows.map { $0.replacingOccurrences(of: "\\s+$", with: "", options: .regularExpression) }.joined(separator: "\n").trimmingCharacters(in: .newlines)
    }
    var selectedText: String? { selectionActive ? getSelection() : nil }
    func focus() {
        #if os(macOS)
        window?.makeFirstResponder(self)
        #else
        _ = becomeFirstResponder()
        #endif
    }

    /// The terminal's own replies. They come from the thread that delivers the output.
    nonisolated override func send(source: SwiftTerm.Terminal, data: ArraySlice<UInt8>) {
        let d = Data(data)
        DispatchQueue.main.async { MainActor.assumeIsolated { self.session?.answer(d) } }
    }
    func send(source: SwiftTerm.TerminalView, data: ArraySlice<UInt8>) { session?.type(Data(data)) }
    func sizeChanged(source: SwiftTerm.TerminalView, newCols: Int, newRows: Int) { session?.resized(size) }
    // Titles and folders reach the session through the core.
    func setTerminalTitle(source: SwiftTerm.TerminalView, title: String) {}
    func hostCurrentDirectoryUpdate(source: SwiftTerm.TerminalView, directory: String?) {}
    func scrolled(source: SwiftTerm.TerminalView, position: Double) {}
    func rangeChanged(source: SwiftTerm.TerminalView, startY: Int, endY: Int) {}
    func bell(source: SwiftTerm.TerminalView) { session?.rang() }
    func requestOpenLink(source: SwiftTerm.TerminalView, link: String, params: [String: String]) {
        guard let u = URL(string: link), ["http", "https", "mailto"].contains(u.scheme?.lowercased() ?? "") else { return }
        #if os(macOS)
        NSWorkspace.shared.open(u)
        #else
        UIApplication.shared.open(u)
        #endif
    }
    func clipboardCopy(source: SwiftTerm.TerminalView, content: Data) {
        guard session != nil, applied?.preferences.remoteClipboard == true, let t = String(data: content, encoding: .utf8) else { return }
        Clipboard.text = t
    }

    func find(_ text: String, forward: Bool, caseSensitive: Bool, regex: Bool) -> (index: Int, total: Int) {
        let o = SwiftTerm.SearchOptions(caseSensitive: caseSensitive, regex: regex)
        highlightsAllSearchMatches = true
        // The newest output is at the bottom, so searching starts there.
        _ = forward ? findNext(text, options: o) : findPrevious(text, options: o)
        return searchMatchSummary(text, options: o)
    }
    func endFind() { clearSearch() }
    func goToPrompt(_ next: Bool) -> Bool {
        guard let row = next ? nextSemanticPromptRow() : previousSemanticPromptRow() else { return false }
        scrollTo(row: row)
        return true
    }
    func clear() {
        clearScrollback()
        session?.type(Data([0x0c]))
    }
    func resetScreen() {
        feed(text: "\u{1b}c")
        clearScrollback()
    }

    private func pasteClipboard() -> Bool {
        guard let session else { return true }
        let files = Clipboard.files()
        if !files.isEmpty {
            onPasteFiles?(files)
            return true
        }
        guard let t = Clipboard.text else { return true }
        let lines = t.trimmingCharacters(in: .newlines)
        // Inside brackets the shell waits for Return by itself.
        if applied?.preferences.confirmMultilinePaste == true, lines.contains("\n"), !bracketedPaste, let confirmPaste { confirmPaste(t) } else { session.paste(t) }
        return true
    }
    #if os(macOS)
    override func paste(_ sender: Any) { if !pasteClipboard() { super.paste(sender) } }
    override func rightMouseDown(with event: NSEvent) {
        if applied?.preferences.rightClickPastes == true { paste(self) } else { super.rightMouseDown(with: event) }
    }
    override func menu(for event: NSEvent) -> NSMenu? {
        let m = NSMenu()
        func add(_ title: String, _ command: AppCommand) {
            let i = NSMenuItem(title: title, action: #selector(run(_:)), keyEquivalent: "")
            (i.target, i.representedObject) = (self, command.rawValue)
            m.addItem(i)
        }
        if selectionActive { m.addItem(withTitle: "Copy", action: #selector(copy(_:)), keyEquivalent: "").target = self }
        m.addItem(withTitle: "Paste", action: #selector(paste(_:)), keyEquivalent: "").target = self
        m.addItem(.separator())
        for c in [AppCommand.typePassword, .uploadFile, .snippets, .history] { add(c.title, c) }
        m.addItem(.separator())
        for c in [AppCommand.splitRight, .splitDown, .find, .selectOutput, .clear] { add(c.title, c) }
        if selectionActive {
            m.addItem(.separator())
            let i = NSMenuItem(title: "Save Selection as Snippet", action: #selector(saveSelection), keyEquivalent: "")
            i.target = self
            m.addItem(i)
        }
        return m
    }
    @objc private func run(_ i: NSMenuItem) {
        if let c = (i.representedObject as? String).flatMap(AppCommand.init) { TerminalViews.shared.perform?(c, session) }
    }
    @objc private func saveSelection() { if let t = selectedText { TerminalViews.shared.saveSnippet?(t) } }
    /// Returns true if the key was used for the list of suggestions.
    func takeForSuggestions(_ e: NSEvent) -> Bool {
        guard e.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty else { return false }
        return switch e.keyCode {
        case 125: suggestionKey(.down)
        case 126: suggestionKey(.up)
        case 36: suggestionKey(.enter)
        case 48: suggestionKey(.tab)
        case 53: suggestionKey(.escape)
        default: false
        }
    }
    #else
    override func paste(_ sender: Any?) { if !pasteClipboard() { super.paste(sender) } }
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if let k = presses.first?.key, k.modifierFlags.intersection([.command, .alternate, .control, .shift]).isEmpty {
            let used = switch k.keyCode {
            case .keyboardDownArrow: suggestionKey(.down)
            case .keyboardUpArrow: suggestionKey(.up)
            case .keyboardReturnOrEnter: suggestionKey(.enter)
            case .keyboardTab: suggestionKey(.tab)
            case .keyboardEscape: suggestionKey(.escape)
            default: false
            }
            if used { return }
        }
        super.pressesBegan(presses, with: event)
    }
    #endif

    private enum ListKey { case up, down, enter, tab, escape }
    /// Arrow down enters the list; everything else belongs to the shell until then.
    private func suggestionKey(_ k: ListKey) -> Bool {
        guard let session, !session.suggestions.isEmpty else { return false }
        guard let chosen = session.chosenSuggestion else {
            if k == .down { session.moveSuggestion(1) } else if k == .escape { session.hideSuggestions() } else { return false }
            return true
        }
        switch k {
        case .down: session.moveSuggestion(1)
        case .up: session.moveSuggestion(-1)
        case .enter, .tab: session.accept(session.suggestions[chosen], run: false)
        case .escape: session.hideSuggestions()
        }
        return true
    }

    #if os(iOS)
    private var swiped: CGPoint = .zero
    private var pinchStart = 0.0
    private var held: CGPoint = .zero
    private var doubleTapper: UITapGestureRecognizer?
    private lazy var bar = KeyboardBar(self)

    private func installGestures() {
        let pan = UIPanGestureRecognizer(target: self, action: #selector(swipe(_:)))
        pan.allowedTouchTypes = [UITouch.TouchType.direct.rawValue as NSNumber]
        pan.delegate = SidewaysOnly.shared
        addGestureRecognizer(pan)
        addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(pinch(_:))))
        let three = UITapGestureRecognizer(target: self, action: #selector(threeFingerTap))
        three.numberOfTouchesRequired = 3
        addGestureRecognizer(three)
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(holdAndDrag(_:)))
        hold.minimumPressDuration = 0.35
        hold.allowedTouchTypes = [UITouch.TouchType.direct.rawValue as NSNumber]
        hold.delegate = HoldAndDrag.shared
        addGestureRecognizer(hold)
        // The terminal's own one, so that a single tap keeps waiting for it.
        doubleTapper = gestureRecognizers?.lazy.compactMap { $0 as? UITapGestureRecognizer }.first { $0.numberOfTapsRequired == 2 }
    }
    private static let selectsWord = Selector(("doubleTap:"))
    private func setDoubleTap(_ a: DoubleTapAction) {
        guard let g = doubleTapper, responds(to: Self.selectsWord) else { return }
        g.removeTarget(self, action: nil)
        g.addTarget(self, action: a == .tab ? #selector(tappedTwice) : Self.selectsWord)
    }
    @objc private func tappedTwice() {
        if !isFirstResponder { focus() }
        session?.press(.tab)
    }
    fileprivate var holdsForArrows: Bool { applied?.preferences.holdForArrows ?? false }
    @objc private func holdAndDrag(_ g: UILongPressGestureRecognizer) {
        let at = g.location(in: self)
        // The place moves along when the output scrolls.
        let p = CGPoint(x: at.x, y: at.y - contentOffset.y)
        if g.state == .began { held = p }
        guard g.state == .changed else { return }
        let (x, y) = (Int((p.x - held.x) / 16), Int((p.y - held.y) / 24))
        guard x != 0 || y != 0 else { return }
        (held.x, held.y) = (held.x + CGFloat(x) * 16, held.y + CGFloat(y) * 24)
        for _ in 0..<abs(x) { session?.press(x > 0 ? .right : .left) }
        for _ in 0..<abs(y) { session?.press(y > 0 ? .down : .up) }
    }
    @objc private func threeFingerTap() { paste(nil) }
    @objc private func swipe(_ g: UIPanGestureRecognizer) {
        let at = g.translation(in: self)
        switch applied?.preferences.swipe {
        case .arrows:
            if g.state == .began { swiped = .zero }
            let steps = Int((at.x - swiped.x) / 16)
            guard steps != 0 else { return }
            swiped.x += CGFloat(steps) * 16
            for _ in 0..<abs(steps) { session?.press(steps > 0 ? .right : .left) }
        case .switchTab:
            if g.state == .ended, abs(at.x) > 80 { TerminalViews.shared.perform?(at.x > 0 ? .previousTab : .nextTab, session) }
        default: break
        }
    }
    @objc private func pinch(_ g: UIPinchGestureRecognizer) {
        guard let session, let base = applied?.fontSize else { return }
        if g.state == .began { pinchStart = base - session.zoom }
        if g.state == .changed || g.state == .ended {
            let wanted = (base * g.scale).rounded()
            if abs(wanted - base) >= 1 {
                session.zoom = min(max(wanted, 6), 48) - pinchStart
                g.scale = 1
            }
        }
    }
    private func updateBar(_ look: TerminalLook, _ p: AppLogic.Preferences) {
        guard let session else { return }
        setDoubleTap(p.doubleTap)
        bar.show(session, p.bar, background: RGB(look.theme.background).platform, dark: look.theme.isDark)
        if inputAccessoryView !== bar {
            inputAccessoryView = bar
            reloadInputViews()
        }
    }
    #endif
}

#if os(iOS)
private final class SidewaysOnly: NSObject, UIGestureRecognizerDelegate {
    static let shared = SidewaysOnly()
    func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool {
        guard let p = g as? UIPanGestureRecognizer, let v = p.view as? TermView, !v.selectionActive else { return false }
        let m = p.velocity(in: v)
        return abs(m.x) > abs(m.y) * 1.5
    }
}
private final class HoldAndDrag: NSObject, UIGestureRecognizerDelegate {
    static let shared = HoldAndDrag()
    func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool { (g.view as? TermView).map { $0.holdsForArrows && !$0.selectionActive } ?? false }
    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { other is UILongPressGestureRecognizer }
}
#endif

/// Keeps the views of all sessions, so that a terminal is the same after switching tabs.
@MainActor
final class TerminalViews {
    static let shared = TerminalViews()
    private var views: [UUID: TermView] = [:]
    var perform: ((AppCommand, Session?) -> Void)?
    var saveSnippet: ((String) -> Void)?
    private var monitor: Any?

    init() {
        #if os(macOS)
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { e in
            if let v = e.window?.firstResponder as? TermView, v.takeForSuggestions(e) { nil } else { e }
        }
        #endif
    }
    func view(_ s: Session) -> TermView {
        if let v = views[s.id] { return v }
        let v = TermView(s)
        views[s.id] = v
        return v
    }
    func existing(_ s: Session) -> TermView? { views[s.id] }
    func remove(_ id: UUID) {
        guard let v = views.removeValue(forKey: id) else { return }
        v.removeFromSuperview()
        Self.end(v)
    }
    static func end(_ v: TermView) {
        Task {
            // Drawing may still be going on.
            for _ in 0..<50 where !v.updateUiClosed() { try? await Task.sleep(for: .milliseconds(20)) }
        }
    }
}

struct TerminalScreen {
    let view: TermView
    let look: TerminalLook
    let preferences: AppLogic.Preferences
    var fixedSize: PtySize?

    @MainActor final class Holder: PlatformView {
        var view: TermView? {
            didSet {
                guard oldValue !== view else { return }
                if oldValue?.superview === self { oldValue?.removeFromSuperview() }
                if let view { addSubview(view) }
            }
        }
        var look: TerminalLook?
        var preferences = AppLogic.Preferences()
        var fixed: PtySize?

        func arrange() {
            guard let view, let look, bounds.width > 20, bounds.height > 20 else { return }
            if view.superview !== self { addSubview(view) }
            guard let fixed else {
                view.apply(look, preferences)
                if view.frame != bounds { view.frame = bounds }
                return
            }
            // Somebody else's terminal: same columns and rows, as large as fits.
            view.apply(look, preferences, fontSize: 20)
            view.resize(cols: Int(fixed.cols), rows: Int(fixed.rows))
            let full = view.getOptimalFrameSize().size
            let scale = min(bounds.width / max(full.width, 1), bounds.height / max(full.height, 1))
            view.apply(look, preferences, fontSize: max(4, min((20 * scale * 2).rounded(.down) / 2, look.fontSize * 1.6)))
            view.resize(cols: Int(fixed.cols), rows: Int(fixed.rows))
            view.frame = .init(origin: .zero, size: view.getOptimalFrameSize().size)
        }
        #if os(macOS)
        override var isFlipped: Bool { true }
        override func layout() {
            super.layout()
            arrange()
        }
        #else
        override func layoutSubviews() {
            super.layoutSubviews()
            arrange()
        }
        #endif
    }
    @MainActor private func update(_ h: Holder) {
        // The view may have moved to another holder meanwhile; the newest one gets it.
        (h.look, h.preferences, h.fixed) = (look, preferences, fixedSize)
        h.view = view
        h.arrange()
    }
}
#if os(macOS)
extension TerminalScreen: NSViewRepresentable {
    func makeNSView(context: Context) -> Holder { Holder() }
    func updateNSView(_ v: Holder, context: Context) { update(v) }
}
#else
extension TerminalScreen: UIViewRepresentable {
    func makeUIView(context: Context) -> Holder { Holder() }
    func updateUIView(_ v: Holder, context: Context) { update(v) }
}
#endif
