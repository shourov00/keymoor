import AppLogic
import SwiftUI

struct SecurityCheck: View {
    private enum Opened: Identifiable {
        case host(HostEntry), group(GroupEntry), identity(IdentityEntry), key(KeyEntry)
        var id: String {
            switch self {
            case .host(let e): e.id
            case .group(let e): e.id
            case .identity(let e): e.id
            case .key(let e): e.id
            }
        }
    }
    @Environment(AppModel.self) private var app
    @State private var risks: [Risk]?
    @State private var leaks: LeakReport?
    @State private var opened: Opened?
    var body: some View {
        Section {
            if let risks {
                if risks.isEmpty { Label { Text("Nothing to improve was found") } icon: { Image(systemName: "checkmark.shield").foregroundStyle(Look.ok) } }
                ForEach(risks, id: \.kind) { r in
                    Fold(r.kind.title, symbol: r.kind.symbol, summary: "\(r.items.count)", color: r.kind.isSerious ? Look.warn : nil) {
                        Hint(r.kind.advice)
                        list(r.items)
                    }
                }
            }
        } header: { Text("Security Check") }
        .onAppear(perform: look)
        .sheet(item: $opened, onDismiss: look) { o in
            switch o {
            case .host(let e): HostEditor(entry: e)
            case .group(let e): GroupEditor(entry: e)
            case .identity(let e): IdentityEditor(entry: e)
            case .key(let e): KeyDetails(entry: e)
            }
        }
        Section {
            if let leaks {
                if leaks.leaked.isEmpty {
                    Label { Text(leaks.checked == 0 ? "No passwords are saved" : "\(Words.count(Int(leaks.checked), "password")) checked, not found in any leak") } icon: { Image(systemName: "checkmark.shield").foregroundStyle(Look.ok) }
                }
                ForEach(Array(leaks.leaked.enumerated()), id: \.offset) { _, l in
                    Fold("Leaked password", symbol: "exclamationmark.shield", summary: l.items.map(\.title).formatted(), color: Look.bad) {
                        Hint("Seen \(l.times.formatted()) times in stolen data. Change it on the server first, then here.")
                        list(l.items)
                    }
                }
            }
            WorkButton("Check for Leaked Passwords") { leaks = try await app.core.checkLeaks() }.accessibilityIdentifier("check-leaks")
        } footer: { Hint("Asks haveibeenpwned.com. No password leaves this device: only the first 5 characters of its hash are sent, which fit hundreds of passwords.") }
    }
    private func list(_ items: [RiskItem]) -> some View {
        ForEach(items, id: \.id) { i in
            Button { open(i) } label: {
                HStack {
                    Text(i.title).lineLimit(1)
                    Spacer()
                    Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Look.textFaint).accessibilityHidden(true)
                }
                .padding(.leading, 34).contentShape(.rect)
            }
            .buttonStyle(.plain)
        }
    }
    private func look() {
        risks = app.attempt { try app.core.securityRisks() }
    }
    private func open(_ i: RiskItem) {
        opened = switch i.kind {
        case .host: app.library.host(i.id).map(Opened.host)
        case .group: app.library.group(i.id).map(Opened.group)
        case .identity: app.library.identities.first { $0.id == i.id }.map(Opened.identity)
        case .key: app.library.keys.first { $0.id == i.id }.map(Opened.key)
        default: nil
        }
    }
}

extension RiskKind {
    fileprivate var isSerious: Bool {
        switch self {
        case .telnet, .samePassword, .oldAlgorithms, .weakKey: true
        case .agentForwarding, .passwordLogin, .unusedKey: false
        }
    }
    fileprivate var title: String {
        switch self {
        case .telnet: "Connections without encryption"
        case .samePassword: "Same password in several places"
        case .oldAlgorithms: "Old encryption is allowed"
        case .weakKey: "Weak keys"
        case .agentForwarding: "Servers that may use your keys"
        case .passwordLogin: "Login with a password only"
        case .unusedKey: "Keys that no host uses"
        }
    }
    fileprivate var symbol: String {
        switch self {
        case .telnet: "lock.open"
        case .samePassword: "square.on.square"
        case .oldAlgorithms: "clock.badge.exclamationmark"
        case .weakKey: "key.slash"
        case .agentForwarding: "arrowshape.turn.up.right"
        case .passwordLogin: "ellipsis.rectangle"
        case .unusedKey: "key"
        }
    }
    fileprivate var advice: String {
        switch self {
        case .telnet: "Telnet sends everything in the clear, the password too. Use SSH if the server has it."
        case .samePassword: "Whoever learns the password of one can log in to all of them."
        case .oldAlgorithms: "Update the SSH server, then turn off old algorithms in the host."
        case .weakKey: "DSA keys and short RSA keys are no longer safe. Make a new key, put it on the servers, then delete the old one."
        case .agentForwarding: "While you are connected, an administrator of the server can log in elsewhere with your keys. A jump host does not need this."
        case .passwordLogin: "A key cannot be guessed. Make one in Keys and choose “Put on a Host…”."
        case .unusedKey: "If you do not need a key any more, delete it in Keys."
        }
    }
}
