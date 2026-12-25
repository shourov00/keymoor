import AppLogic
import SwiftUI

struct MachinesView: View {
    @Environment(AppModel.self) private var app
    @State private var adds = false
    @State private var ending: String?
    @State private var edited: HostEntry?
    var body: some View {
        let m = app.machines!
        ZStack {
            if m.servers.isEmpty {
                Nothing(title: "Reach Your Machines from Anywhere", symbol: HomeSection.machines.symbol, text: "A computer at home or a server without a public address calls one of your servers. You reach it through that one, without opening a port and without a VPN.", button: "Add a Machine…") { adds = true }
            } else {
                Page { ForEach(m.servers, id: \.self) { s in part(s) } }
            }
        }
        .buttonStyle(.bordered)
        .navigationTitle(HomeSection.machines.title)
        .toolbar { if !m.servers.isEmpty { BarItem { BarButton(title: "Add a Machine", symbol: "plus", isMain: true) { adds = true } } } }
        .onAppear { m.look() }.onDisappear { m.rest() }
        .sheet(isPresented: $adds) { AddMachine() }
        .sheet(item: $edited) { HostEditor(entry: $0) }
        .confirmationDialog("End private access through \(name(ending))?", isPresented: Binding { ending != nil } set: { if !$0 { ending = nil } }, titleVisibility: .visible) {
            Button("End", role: .destructive) { if let s = ending { app.attempt { try await app.machines.close(s); app.report("Private access is off") } } }
        } message: { Text("None of its machines can be reached through it any more, and their hosts are deleted here. The account and the rule are taken off the server.") }
    }
    private func name(_ id: String?) -> String { id.flatMap { app.library.host($0)?.value.title } ?? "a deleted host" }
    @ViewBuilder private func part(_ s: String) -> some View {
        let w = app.machines.ways[s] ?? .init()
        Heading("Through \(name(s))", w.list?.machines.count) {
            Menu { Button("End Private Access…", systemImage: "xmark", role: .destructive) { ending = s } } label: { Dots() }.iconMenu().accessibilityLabel("More for \(name(s))")
        }
        if !w.problem.isEmpty { Note(Words.sentence(w.problem) + (w.list == nil ? "" : " What you see may be old."), tone: .bad) { WorkButton("Try Again") { await app.machines.refresh(s) } } }
        ForEach(w.list?.asking ?? [], id: \.id) { AskingRow(server: s, asking: $0) }
        if let list = w.list {
            if let p = list.problem { Note(Words.sentence(p), tone: .warn) {} } else if list.machines.isEmpty, list.asking.isEmpty { Text("No machines yet.").foregroundStyle(Look.textFaint) }
            Cards { ForEach(list.machines, id: \.id) { MachineCard(server: s, machine: $0, edit: { edited = $0 }) } }
        } else if w.problem.isEmpty { Loading("Asking \(name(s))…") }
    }
}

private struct AskingRow: View {
    let server: String
    let asking: AskingMachine
    var done: () -> Void = {}
    @Environment(AppModel.self) private var app
    var body: some View {
        let about = [asking.offer.system, asking.offer.user].filter { !$0.isEmpty }.joined(separator: ", ")
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 3) {
                Text("\(asking.offer.name) asks to be let in").fontWeight(.semibold)
                Text("\(about). Approve it only if that machine shows the code **\(asking.code)**.").foregroundStyle(Look.textSoft).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer(minLength: 0)
                WorkButton("Refuse") { await run { try await app.machines.endInvitation(asking.id, server); app.report("It was not let in") } }
                WorkButton("Approve") { await run { try await app.machines.approve(asking, server); app.report("\(asking.offer.name) is a host now") } }
            }
            .lineLimit(1).buttonStyle(.bordered)
        }
        .font(.callout).padding(12).frame(maxWidth: .infinity, alignment: .leading).background(Tone.warn.soft, in: .rect(cornerRadius: Look.Radius.medium))
    }
    private func run(_ work: () async throws -> Void) async {
        do { try await work(); done() } catch { app.report(error) }
    }
}

private struct MachineCard: View {
    let server: String
    let machine: LinkedMachine
    let edit: (HostEntry) -> Void
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    @State private var removes = false
    var body: some View {
        let saved = app.machines.host(server, machine).flatMap { app.library.host($0) }
        let name = saved?.value.title ?? machine.name
        HStack(spacing: 12) {
            if let saved { HostIcon(host: saved.value) } else { KindMark(symbol: "desktopcomputer", size: Look.icon) }
            VStack(alignment: .leading, spacing: 2) {
                Text(name).fontWeight(.semibold).lineLimit(1)
                Text(machine.system).font(.caption).foregroundStyle(Look.textSoft).lineLimit(1)
                HStack(spacing: 5) {
                    Circle().fill(machine.online ? Look.ok : Look.textFaint).frame(width: 7, height: 7).accessibilityHidden(true)
                    Text(state).lineLimit(1)
                }
                .font(.caption).foregroundStyle(machine.online ? Look.ok : Look.textFaint)
            }
            Spacer(minLength: 0)
            Menu {
                Button("Connect", systemImage: "terminal", action: open)
                if let saved { Button("Edit Host…", systemImage: "pencil") { edit(saved) } }
                Divider()
                Button("Remove…", systemImage: "trash", role: .destructive) { removes = true }
            } label: { Dots() }
            .iconMenu().accessibilityLabel("More for \(name)")
        }
        .padding(12).frame(maxWidth: .infinity, alignment: .leading).pressCard().onTapGesture(perform: open)
        .accessibilityAction(named: "Connect", open)
        .confirmationDialog("Remove \(name)?", isPresented: $removes, titleVisibility: .visible) {
            Button("Remove", role: .destructive) { app.attempt { try await app.machines.drop(machine, server); app.report("\(name) is removed") } }
        } message: { Text("It cannot be reached through \(app.library.host(server)?.value.title ?? "the server") any more, and its host is deleted here. The machine itself stays as it is and stops calling.") }
    }
    private var state: String {
        if machine.online { return machine.since.map { "Online, connected \(ago($0))" } ?? "Online" }
        return machine.seen.map { "Offline, last seen \(ago($0))" } ?? "Never connected"
    }
    private func open() {
        if let h = app.machines.host(server, machine) { _ = window.openHost(h); return }
        app.attempt { _ = window.openHost(try await app.machines.save(machine, server)) }
    }
}

private struct AddMachine: View {
    private static let other = "other"
    private enum System { case unix, windows }
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var server = ""
    @State private var machine = ""
    @State private var system = System.unix
    @State private var invited: MachineInvitation?
    @State private var problem = ""
    @State private var busy = false
    var body: some View {
        let byHand = machine == Self.other
        SheetFrame(
            title: invited == nil ? "Add a Machine" : "Run This on the Machine",
            close: .init(title: invited == nil ? "Cancel" : "Cancel the Invitation", isEnabled: !busy, run: cancel),
            confirm: .init(title: invited != nil ? "Close" : byHand ? "Get the Script" : "Add", isEnabled: invited != nil || (!server.isEmpty && !machine.isEmpty && server != machine && !busy)) { if invited == nil { run() } else { dismiss() } }
        ) {
            GroupedForm {
                if !problem.isEmpty { Section { Label(Words.sentence(problem), systemImage: "exclamationmark.circle").foregroundStyle(Look.bad).textSelection(.enabled) } }
                if let invited { script(invited) } else { choice(byHand) }
            }
        }
        #if os(macOS)
        .frame(width: 560, height: 600)
        #endif
        .interactiveDismissDisabled(busy)
        .overlay { if let q = app.prompts.question(for: nil) { QuestionCard(question: q).id(q.id) } }
        .onAppear { server = app.machines.servers.first ?? "" }
    }
    @ViewBuilder private func choice(_ byHand: Bool) -> some View {
        let linked = Set(app.machines.hosts.map(\.hostId))
        let all = app.library.hosts.filter { ServerPicker.fits($0) && !linked.contains($0.id) }.sorted { $0.value.title.localizedStandardCompare($1.value.title) == .orderedAscending }
        Section {
            Picker("Machine", selection: $machine) {
                Text("Choose").tag("")
                ForEach(all.filter { $0.id != server }) { Text($0.value.title).tag($0.id) }
                Divider()
                Text("Another one, which I set up by hand").tag(Self.other)
            }
            Picker("Reach it through", selection: $server) {
                Text("Choose").tag("")
                ForEach(all.filter { $0.id != machine }) { Text($0.value.title).tag($0.id) }
            }
        } footer: { Hint("The machine is one of your hosts, if this device reaches it now. The server needs Linux and a public address.") }
        if busy { Section { HStack(spacing: 10) { ProgressView().controlSize(.small); Text(byHand ? "Setting up the server…" : "Connecting the two. This takes up to a minute…") } } } else {
            Section {
                row("desktopcomputer", "On the machine", "A small script that starts with it and calls your server. No port is opened, and your router stays as it is. Nothing is downloaded: it uses the SSH that is there.")
                row("server.rack", "On the server", "An account without a password that may do nothing but hold the line, and a rule for it in the settings of SSH.")
                row("lock", "Safe", "SSH stays encrypted from this device to the machine. The server passes it on and cannot read it.")
                row("arrow.uturn.backward", "Undo", "Remove the machine here at any time. Both need administrator rights now.")
            }
        }
    }
    @ViewBuilder private func script(_ i: MachineInvitation) -> some View {
        let text = system == .unix ? i.unix : i.windows
        Section {
            Picker("It runs", selection: $system) { Text("Linux or macOS").tag(System.unix); Text("Windows").tag(System.windows) }
            ScrollView { Text(text).font(.caption.monospaced()).frame(maxWidth: .infinity, alignment: .leading) }.frame(height: 150)
            HStack { Button("Copy", systemImage: "doc.on.doc") { Clipboard.text = text; app.report("Copied") }; Spacer(); ShareLink(item: text) }
        } footer: {
            Hint((system == .unix ? "Paste it into a terminal of the machine. It asks for the password of an administrator there." : "Paste it into PowerShell, started as an administrator. The Windows feature OpenSSH Server has to be on.") + " It works once, for one hour, and can only ask to be let in.")
        }
        Section {
            if let a = app.machines.ways[server]?.list?.asking.first(where: { $0.id == i.id }) { AskingRow(server: server, asking: a) { dismiss() } } else {
                HStack(spacing: 10) { ProgressView().controlSize(.small); Text("Waiting for the machine. You can close this; it also appears under Machines.").foregroundStyle(Look.textSoft) }
            }
        }
    }
    private func row(_ symbol: String, _ title: String, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: symbol).foregroundStyle(.tint).frame(width: 22)
            VStack(alignment: .leading, spacing: 2) { Text(title).fontWeight(.medium); Text(text).font(.callout).foregroundStyle(Look.textSoft).fixedSize(horizontal: false, vertical: true) }
        }
    }
    private func cancel() {
        if let i = invited { app.attempt { try await app.machines.endInvitation(i.id, server) } }
        dismiss()
    }
    private func run() {
        (problem, busy) = ("", true)
        Task {
            defer { busy = false }
            do {
                if machine == Self.other { invited = try await app.machines.invite(server); return }
                let id = try await app.machines.link(machine, through: server)
                app.report("\(app.library.host(id)?.value.title ?? "The machine") can be reached from anywhere")
                dismiss()
            } catch CoreError.Cancelled { problem = "Without logging in this is not possible." } catch { problem = error.localizedDescription }
        }
    }
}
