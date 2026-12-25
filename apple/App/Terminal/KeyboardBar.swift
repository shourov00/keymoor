#if os(iOS)
import AppLogic
import SwiftUI
import UIKit

final class KeyboardBar: UIInputView {
    private unowned let view: TermView
    private weak var session: Session?
    private var groups: [BarGroup]?
    private let scroll = UIScrollView()
    private let row = UIStackView()
    private var modifiers: [(BarKey, KeyButton)] = []

    init(_ v: TermView) {
        view = v
        super.init(frame: .init(x: 0, y: 0, width: 400, height: 48), inputViewStyle: .keyboard)
        allowsSelfSizing = false
        autoresizingMask = .flexibleWidth
        scroll.frame = bounds
        scroll.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        scroll.showsHorizontalScrollIndicator = false
        scroll.contentInsetAdjustmentBehavior = .never
        scroll.contentInset = .init(top: 0, left: 10, bottom: 0, right: 10)
        (row.spacing, row.alignment) = (6, .center)
        row.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(row)
        addSubview(scroll)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor),
            row.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor),
            row.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
            row.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor),
            row.heightAnchor.constraint(equalTo: scroll.frameLayoutGuide.heightAnchor),
        ])
        // Typing a letter ends Control and Alt.
        for n in ["SwiftTerm.TerminalView.controlModifierReset", "SwiftTerm.TerminalView.metaModifierReset"] {
            NotificationCenter.default.addObserver(self, selector: #selector(showModifiers), name: .init(n), object: nil)
        }
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    func show(_ s: Session, _ bar: [BarGroup], background: UIColor, dark: Bool) {
        session = s
        backgroundColor = background
        overrideUserInterfaceStyle = dark ? .dark : .light
        guard bar != groups else { return }
        groups = bar
        modifiers = []
        row.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for g in bar where !g.hidden && !g.keys.isEmpty {
            if let last = row.arrangedSubviews.last { row.setCustomSpacing(16, after: last) }
            for k in g.keys {
                let b = KeyButton(k) { [weak self] in self?.press(k) }
                if k == .control || k == .option { modifiers.append((k, b)) }
                row.addArrangedSubview(b)
            }
        }
        showModifiers()
    }
    @objc private func showModifiers() {
        for (k, b) in modifiers { b.isSelected = k == .control ? view.controlModifier : view.metaModifier }
    }

    private func press(_ k: BarKey) {
        guard let session else { return }
        let app = TerminalViews.shared
        switch k {
        case .control: view.controlModifier.toggle()
        case .option: view.metaModifier.toggle()
        case .paste: view.paste(nil)
        case .password: app.perform?(.typePassword, session)
        case .snippets: app.perform?(.snippets, session)
        case .history: app.perform?(.history, session)
        case .assistant: app.perform?(.suggestCommand, session)
        case .upload: app.perform?(.uploadFile, session)
        case .hideKeyboard: _ = view.resignFirstResponder()
        default:
            session.press(k, control: view.controlModifier, option: view.metaModifier)
            (view.controlModifier, view.metaModifier) = (false, false)
        }
        showModifiers()
    }
}

private final class KeyButton: UIButton {
    private let press: () -> Void
    private var repeating: Timer?
    private var repeated = false

    init(_ k: BarKey, press: @escaping () -> Void) {
        self.press = press
        super.init(frame: .zero)
        var c = UIButton.Configuration.filled()
        c.contentInsets = .init(top: 8, leading: 10, bottom: 8, trailing: 10)
        c.background.cornerRadius = 7
        if let s = k.symbol { c.image = UIImage(systemName: s, withConfiguration: UIImage.SymbolConfiguration(pointSize: 15, weight: .medium)) } else {
            c.attributedTitle = .init(k.label, attributes: .init([.font: UIFont.systemFont(ofSize: 15, weight: .medium)]))
        }
        configuration = c
        configurationUpdateHandler = { b in
            b.configuration?.baseBackgroundColor = b.isSelected ? .tintColor : b.isHighlighted ? .systemGray2 : .secondarySystemFill
            b.configuration?.baseForegroundColor = b.isSelected ? UIColor(Look.onAccent) : .label
        }
        accessibilityLabel = k.label
        widthAnchor.constraint(greaterThanOrEqualToConstant: 42).isActive = true
        heightAnchor.constraint(equalToConstant: 36).isActive = true
        setContentHuggingPriority(.required, for: .horizontal)
        addAction(UIAction { [weak self] _ in self?.released() }, for: .touchUpInside)
        guard k.repeats else { return }
        addAction(UIAction { [weak self] _ in self?.held() }, for: .touchDown)
        addAction(UIAction { [weak self] _ in self?.stop() }, for: [.touchUpOutside, .touchCancel, .touchDragExit])
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    private func released() {
        let done = repeated
        stop()
        if !done { press() }
    }
    private func held() {
        stop()
        let t = Timer(fire: .now + 0.4, interval: 0.08, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.repeated = true
                self?.press()
            }
        }
        // Also while something scrolls.
        RunLoop.main.add(t, forMode: .common)
        repeating = t
    }
    private func stop() {
        repeating?.invalidate()
        (repeating, repeated) = (nil, false)
    }
    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { stop() }
    }
}
#endif
