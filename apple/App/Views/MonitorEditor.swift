import AppLogic
import SwiftUI

struct MonitorEditor: View {
    let draft: MonitorDraft
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var c: MonitorConfig
    @State private var headers: String
    @State private var busy = false
    init(draft: MonitorDraft) {
        self.draft = draft
        _c = State(initialValue: draft.config)
        _headers = State(initialValue: (draft.config.headers ?? []).map { $0.joined(separator: ": ") }.joined(separator: "\n"))
    }
    var body: some View {
        Editor(title: draft.monitor == nil ? "New: \(c.kind.title)" : draft.config.name, save: draft.monitor == nil ? "Start Watching" : "Save", canSave: c.isComplete && !busy, height: 620, action: save) {
            Section {
                switch c.kind {
                case .web: FormField("Address", text: text(\.url), prompt: Text(verbatim: "https://shop.example.com")).plainTyping()
                case .port:
                    FormField("Address", text: text(\.host), prompt: Text("db.example.com")).plainTyping()
                    FormField("Port", text: number(\.port, 65535), prompt: Text("5432")).numberKeys()
                case .ping: FormField("Address", text: text(\.host), prompt: Text("router.example.com")).plainTyping()
                case .dns:
                    FormField("Name to look up", text: text(\.host), prompt: Text("example.com")).plainTyping()
                    Picker("Record", selection: text(\.record)) { ForEach(["A", "AAAA", "CNAME", "MX", "TXT", "NS", "CAA", "SRV"], id: \.self) { Text($0).tag($0) } }
                    FormField("Must contain", text: text(\.expect), prompt: Text("Any answer is fine")).plainTyping()
                    FormField("Ask this name server", text: text(\.server), prompt: Text("The hub's own")).plainTyping()
                case .heartbeat, .server: EmptyView()
                }
                FormField("Name", text: $c.name, prompt: Text(c.guess.isEmpty ? c.kind == .heartbeat ? "Nightly backup" : "Shown instead of the address" : c.guess))
            }
            if c.kind == .heartbeat {
                Section {
                    Picker("Calls every", selection: $c.every) { options([60, 300, 900, 3600, 21600, 43200, 86400, 604_800], c.every) { Words.sentence(Words.every($0)) } }
                    Picker("May be late by", selection: Binding { c.grace ?? 0 } set: { c.grace = $0 }) { options([0, 60, 300, 1800, 3600, 21600], c.grace ?? 0) { $0 == 0 ? "Nothing" : Words.duration(Double($0)) } }
                } footer: { Hint("Counted from the last call, so allow for a job that runs longer on some days.") }
            } else if c.kind != .server {
                Section { Picker("Check every", selection: $c.every) { options([20, 30, 60, 300, 900, 3600, 21600, 86400], c.every) { Words.sentence(Words.every($0)) } } }
            } else { limits }
            MoreOptions(isUsed: draft.monitor != nil) {
                if c.kind == .web { web }
                messages
            }
        }
    }
    private func save() -> Bool {
        busy = true
        Task {
            do { app.monitors.open = try await app.monitors.save(c.tidied, id: draft.monitor); dismiss() } catch { app.report(error) }
            busy = false
        }
        return false
    }
    private var limits: some View {
        Section {
            limit("The processor is above (%)", \.cpu)
            limit("Memory is above (%)", \.memory)
            limit("A disk is above (%)", \.disk)
            Stepper("Processor and memory, for \(Words.count(c.limits?.minutes ?? 5, "minute"))", value: Binding { c.limits?.minutes ?? 5 } set: { c.limits?.minutes = $0 }, in: 1...60)
            Toggle("A container stops or is unhealthy", isOn: Binding { c.containers ?? false } set: { c.containers = $0 })
        } header: { Text("Tell Me When") } footer: { Hint("The average over this time counts, so short bursts do not wake you. An empty field switches one off. For containers the server also sends the names and states of its Docker or Podman containers, and only those that ran are missed.") }
    }
    private func limit(_ title: String, _ k: WritableKeyPath<MonitorLimits, Double>) -> some View {
        TextField(title, text: Binding { c.limits.map { $0[keyPath: k] == 0 ? "" : String(Int($0[keyPath: k])) } ?? "" } set: { if $0.isEmpty { c.limits?[keyPath: k] = 0 } else if let n = Int($0), (0...100).contains(n) { c.limits?[keyPath: k] = Double(n) } }, prompt: Text("Never")).numberKeys()
    }
    @ViewBuilder private var web: some View {
        Section {
            FormField("Status", text: text(\.expect), prompt: Text("200-299")).plainTyping()
            FormField("The page contains", text: text(\.contains)).plainTyping()
            FormField("The page does not contain", text: text(\.lacks), prompt: Text("Error")).plainTyping()
            Toggle("Follow redirects", isOn: Binding { c.follow ?? true } set: { c.follow = $0 })
        } header: { Text("What Is Right") } footer: { Hint("Several statuses with commas, such as 200, 301-308.") }
        Section {
            FormField("Tell me so many days before it ends", text: number(\.certificateDays, 365), prompt: Text("Never")).numberKeys()
            Toggle("Accept any certificate", isOn: Binding { c.ignoreCertificate ?? false } set: { c.ignoreCertificate = $0 })
        } header: { Text("Certificate") } footer: { Hint("Accept any only for your own machines with a certificate nobody else vouches for.") }
        Section {
            Picker("Method", selection: text(\.method)) { ForEach(["GET", "HEAD", "POST", "PUT", "OPTIONS"], id: \.self) { Text($0).tag($0) } }
            FormField("Headers, one per line", text: $headers, prompt: Text("Authorization: Bearer …"), axis: .vertical).lineLimit(2...5).font(.callout.monospaced()).plainTyping()
                .onChange(of: headers) { c.headers = headers.split(separator: "\n").compactMap { l in l.firstIndex(of: ":").map { [l[..<$0].trimmingCharacters(in: .whitespaces), l[l.index(after: $0)...].trimmingCharacters(in: .whitespaces)] } } }
            if c.method != "GET", c.method != "HEAD" { FormField("Body", text: text(\.body), axis: .vertical).lineLimit(2...6).font(.callout.monospaced()).plainTyping() }
        } header: { Text("Request") } footer: { Hint("The hub stores these as they are, unlike your vault.") }
    }
    private var messages: some View {
        Section("Messages") {
            if !c.kind.calls {
                Stepper("Down after \(Words.count(c.tries, "failure"))", value: $c.tries, in: 1...20)
                Stepper("Wait \(Words.count(c.timeout, "second")) for an answer", value: $c.timeout, in: 1...60)
            }
            Picker("While it lasts, tell me again", selection: $c.remind) { Text("Never").tag(0); Text("Every hour").tag(1); Text("Every 4 hours").tag(4); Text("Every day").tag(24) }
            let all = app.monitors.channels ?? []
            Toggle("Use every way to reach me", isOn: Binding { c.channels == nil } set: { c.channels = $0 ? nil : all.map(\.id) })
            if c.channels != nil {
                ForEach(all) { ch in Toggle(ch.name, isOn: Binding { c.channels?.contains(ch.id) == true } set: { if $0 { c.channels?.append(ch.id) } else { c.channels?.removeAll { $0 == ch.id } } }) }
            }
        }
    }
    /// Keeps a value that is not one of ours.
    private func options(_ all: [Int], _ now: Int, _ name: @escaping (Int) -> String) -> some View { ForEach(all.contains(now) ? all : all + [now], id: \.self) { Text(name($0)).tag($0) } }
    private func text(_ k: WritableKeyPath<MonitorConfig, String?>) -> Binding<String> { .init { c[keyPath: k] ?? "" } set: { c[keyPath: k] = $0 } }
    private func number(_ k: WritableKeyPath<MonitorConfig, Int?>, _ most: Int) -> Binding<String> {
        .init { c[keyPath: k].map { $0 == 0 ? "" : String($0) } ?? "" } set: { if $0.isEmpty { c[keyPath: k] = 0 } else if let n = Int($0), (0...most).contains(n) { c[keyPath: k] = n } }
    }
}
