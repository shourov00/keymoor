import AppLogic
import SwiftUI

struct DeviceSettings: View {
    @Environment(AppModel.self) private var app
    @State private var ending: [FirebaseSession] = []
    @State private var problem = ""
    @State private var all = false
    private static let unused = 90.0 * 86_400
    var body: some View {
        if app.sync.route != .firebase, !isDemo {
            Section { GoogleOffer() } footer: { Text("Once you are signed in, this page shows where, and you can sign out other devices from here.") }
        } else {
            let list = isDemo ? Demo.sessions : app.sync.sessions
            let (open, others) = (list.filter { $0.ended == nil }, list.filter { $0.ended == nil && !$0.isThisDevice })
            Section {
                if open.isEmpty { if problem.isEmpty { ProgressView().frame(maxWidth: .infinity) } else { Text(problem).foregroundStyle(Look.textSoft) } }
                ForEach(open, id: \.id) { s in row(s) }
                if !others.isEmpty { Button("Sign Out Everywhere Else…", role: .destructive) { ending = others }.accessibilityIdentifier("sign-out-others") }
            } header: { Text("Signed In") } footer: { Text("A device that is signed out gets nothing new, and needs a code or the recovery key to come back.") }
            .confirmationDialog(ending.count == 1 ? "Sign out “\(ending[0].about.label)”?" : "Sign out \(ending.count) devices?", isPresented: Binding { !ending.isEmpty } set: { if !$0 { ending = [] } }, titleVisibility: .visible) {
                let chosen = ending
                Button("Sign Out", role: .destructive) { end(chosen, erase: false) }
                Button("Sign Out and Erase", role: .destructive) { end(chosen, erase: true) }
            } message: { Text("Signing out leaves what is stored there. Erasing also deletes the vault on it, the next time the app is open there with a connection. That cannot be undone there. If a device was lost, also change the passwords and keys that were on it.") }
            .task {
                while !isDemo, !Task.isCancelled {
                    do { try await app.sync.loadSessions(); problem = "" } catch { problem = error.userText ?? problem }
                    try? await Task.sleep(for: .seconds(30))
                }
            }
            check(others)
            let events = Event.of(list)
            if !events.isEmpty {
                Section("Activity") {
                    ForEach(all ? events : Array(events.prefix(8))) { e in
                        LabeledContent { Text(e.at.date.formatted(date: .abbreviated, time: .shortened)).foregroundStyle(Look.textSoft) } label: { Label(e.text, systemImage: e.symbol) }
                    }
                    if events.count > 8, !all { Button("Show All") { all = true } }
                }
            }
        }
    }
    private func row(_ s: FirebaseSession) -> some View {
        HStack(spacing: 12) {
            Image(systemName: symbol(s)).font(.title3).frame(width: 28).foregroundStyle(.tint)
            VStack(alignment: .leading, spacing: 2) {
                Text(s.about.label)
                Text(s.isThisDevice ? "This device" : active(s)).font(.callout).foregroundStyle(Look.textSoft)
                Text((s.about.system.isEmpty ? "" : s.about.system + ", ") + "signed in " + s.began.date.formatted(date: .abbreviated, time: .omitted)).font(.caption).foregroundStyle(Look.textSoft)
                if !s.opensVault, !s.isThisDevice { Text("Cannot open the vault").font(.caption).foregroundStyle(Look.warn) }
            }
            Spacer()
            if !s.isThisDevice { Button("Sign Out…", role: .destructive) { ending = [s] }.buttonStyle(.borderless).accessibilityLabel("Sign out \(s.about.label)") }
        }
        .accessibilityElement(children: .contain)
    }
    @ViewBuilder private func check(_ others: [FirebaseSession]) -> some View {
        let old = others.filter { Date().timeIntervalSince($0.seen.date) > Self.unused }
        Section("Security Check") {
            point(app.lock.settings.enabled, "The app is locked when you leave it", "The app is not locked. Anybody who has this device open can use your servers.") { Button("Turn On") { app.lock.settings.enabled = true } }
            point(old.isEmpty, "No device is signed in without being used", "\(old.map(\.about.label).formatted()): not used for three months") { Button("Sign Out…") { ending = old } }
            Link("Where your Google account is signed in", destination: URL(string: "https://myaccount.google.com/device-activity")!)
            Link("Security check of your Google account", destination: URL(string: "https://myaccount.google.com/security-checkup")!)
        }
    }
    private func point(_ good: Bool, _ yes: String, _ no: String, @ViewBuilder fix: () -> some View) -> some View {
        HStack {
            Label { Text(good ? yes : no) } icon: { Image(systemName: good ? "checkmark.shield" : "exclamationmark.shield").foregroundStyle(good ? Look.ok : Look.warn) }
            if !good { Spacer(); fix() }
        }
    }
    private func end(_ s: [FirebaseSession], erase: Bool) {
        app.attempt {
            // Somebody who finds this device open shall not reach the others through it.
            guard await app.services.confirmIdentity(reason: erase ? "sign out and erase another device" : "sign out another device") else { return }
            try await app.sync.end(s, erase: erase)
            app.report(s.count == 1 ? "\(s[0].about.label) is signed out" : "\(s.count) devices are signed out")
        }
    }
    private func active(_ s: FirebaseSession) -> String { Date().timeIntervalSince(s.seen.date) < 20 * 60 ? "Active now" : "Active " + s.seen.date.formatted(.relative(presentation: .named)) }
    private func symbol(_ s: FirebaseSession) -> String {
        switch s.about.system.split(separator: " ").first {
        case "macOS": "laptopcomputer"
        case "iPadOS": "ipad"
        case "iOS": "iphone"
        default: "globe"
        }
    }

    private struct Event: Identifiable {
        let id: String
        let at: Int64
        let text: String
        let symbol: String
        static func of(_ list: [FirebaseSession]) -> [Event] {
            list.flatMap { s in
                let name = s.about.label
                var e = [Event(id: s.id + "+", at: s.began, text: "\(name) signed in", symbol: "arrow.right.circle")]
                if let end = s.ended {
                    let how = s.endedBy.map { "\($0) signed \(name) out" } ?? "\(name) signed out"
                    e.append(Event(id: s.id + "-", at: end, text: how + (s.erased ? ", and it was erased" : s.erase ? ", to be erased when it is next online" : ""), symbol: s.erase ? "trash.circle" : "arrow.left.circle"))
                }
                return e
            }
            .sorted { $0.at > $1.at }
        }
    }
}
