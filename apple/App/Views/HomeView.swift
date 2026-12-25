import AppLogic
import SwiftUI
import UniformTypeIdentifiers

struct HostsView: View {
    @Environment(AppModel.self) private var app
    @Environment(WindowModel.self) private var window
    var group: String?
    @State private var opened: String?
    @State private var search = ""
    @State private var tags = Set<String>()
    @State private var editedHost: HostEntry?
    @State private var editedGroup: GroupEntry?
    @State private var selection = Set<String>()
    @State private var selecting = false
    @State private var deleting: [HostEntry] = []
    @State private var served: HostEntry?
    @State private var deletedGroup: GroupEntry?
    @State private var deletedTag: String?
    @State private var imports = false
    @State private var clouds = false
    @State private var nearby = Nearby()
    /// Off at first: looking around makes the system ask for permission.
    @AppStorage("looksNearby") private var looksNearby = false

    var body: some View {
        let lib = app.library
        let hosts = lib.hosts(in: group, search: search, tags: tags, sort: app.preferences.hostSort)
        let groups = search.isEmpty && tags.isEmpty ? lib.subgroups(of: group) : []
        ScrollView {
            VStack(alignment: .leading, spacing: Look.gap) {
                if app.preferences.showTags, !lib.tags.isEmpty { tagBar }
                VStack(alignment: .leading, spacing: Look.gap) {
                    if lib.hosts.isEmpty, lib.groups.isEmpty, search.isEmpty { welcome } else {
                        if search.isEmpty, tags.isEmpty, group == nil { recent }
                        if !groups.isEmpty { title("Groups", groups.count); layout { ForEach(groups) { groupCard($0) } } }
                        if !hosts.isEmpty { title(search.isEmpty ? group == nil && groups.isEmpty ? "All Hosts" : "Hosts" : "Found", hosts.count); layout { ForEach(hosts) { hostCard($0) } } }
                        if hosts.isEmpty, groups.isEmpty { Nothing(title: search.isEmpty ? "Empty" : "Nothing Found", symbol: "server.rack", text: search.isEmpty ? "Drag hosts here or add one." : "Press Return in the command palette to connect to an address directly.") }
                    }
                    if !nearby.found.isEmpty, group == nil { title("In Your Network"); layout { ForEach(nearby.found) { nearbyCard($0) } } }
                }
                .padding(.horizontal, Look.side)
            }
            .padding(.vertical, 16).frame(maxWidth: .infinity, alignment: .leading)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) { if selecting { selectionBar } }
        .navigationTitle(lib.group(group)?.value.label ?? "Hosts")
        .toolbar {
            BarItem { BarMenu(title: "View Options", symbol: "ellipsis") { options } }
            if app.hasLocalTerminal { BarItem { BarButton(title: "Terminal", symbol: "terminal") { window.open(.local) }.help("Open a terminal on this Mac") } }
            BarItem { BarButton(title: "New Host", symbol: "plus", isMain: true) { newHost() }.accessibilityIdentifier("new-host") }
        }
        .searches($search)
        .navigationDestination(item: $opened) { HostsView(group: $0).toolbarTitleDisplayMode(.inline).onPage() }
        .dropDestination(for: String.self) { ids, _ in move(ids, to: group); return true }
        .sheet(item: $editedHost) { HostEditor(entry: $0) }
        .sheet(item: $editedGroup) { GroupEditor(entry: $0) }
        .sheet(isPresented: $imports) { ImportView() }
        .sheet(isPresented: $clouds) { CloudAccountsView() }
        .confirmationDialog(deleting.count == 1 ? "Delete “\(deleting[0].value.title)”?" : "Delete \(deleting.count) hosts?", isPresented: Binding { !deleting.isEmpty } set: { if !$0 { deleting = [] } }, titleVisibility: .visible) {
            Button("Delete", role: .destructive) {
                let list = deleting
                app.change([.host, .portRule]) { for h in list { try app.core.delete(vaultId: h.vaultId, id: h.id, withContents: false) } }
                selection = []
            }
        } message: { Text("Its port forwarding rules are deleted too, on all your devices.") }
        .confirmationDialog("Show “\(served?.value.title ?? "")” in \(ServedHosts.place)?", isPresented: Binding { served != nil } set: { if !$0 { served = nil } }, titleVisibility: .visible) {
            Button("Show") { if let h = served { ServedHosts.add(h.id, app) } }
        } message: { Text("Its login is copied to a second encrypted store on this device. Whoever can use this device can then open the files of this host, also while \(Product.name) is locked.") }
        .confirmationDialog("Delete the group “\(deletedGroup?.value.label ?? "")”?", isPresented: Binding { deletedGroup != nil } set: { if !$0 { deletedGroup = nil } }, titleVisibility: .visible) {
            if let g = deletedGroup {
                Button("Only the Group") { remove(g, contents: false) }
                Button("Group and Its \(lib.hosts(under: g.id).count) Hosts", role: .destructive) { remove(g, contents: true) }
            }
        }
        .confirmationDialog("Remove the tag “\(deletedTag ?? "")” from all hosts?", isPresented: Binding { deletedTag != nil } set: { if !$0 { deletedTag = nil } }, titleVisibility: .visible) {
            Button("Remove", role: .destructive) { if let t = deletedTag { app.delete(tag: t); tags.remove(t) } }
        }
        .onChange(of: looksNearby, initial: true) { if looksNearby { nearby.start() } else { nearby.stop() } }
        .onDisappear { nearby.stop() }
    }

    private func remove(_ g: GroupEntry, contents: Bool) { app.change([.host, .group, .portRule]) { try app.core.delete(vaultId: g.vaultId, id: g.id, withContents: contents) } }
    private func title(_ t: String, _ count: Int? = nil) -> some View {
        Heading(t, count)
    }
    @ViewBuilder private func layout<C: View>(@ViewBuilder _ c: () -> C) -> some View {
        if app.preferences.hostLayout == .grid { LazyVGrid(columns: [.init(.adaptive(minimum: app.preferences.compact ? 240 : Look.card), spacing: Look.gap)], spacing: Look.gap, content: c) } else { LazyVStack(spacing: Look.gap * 0.6, content: c) }
    }
    @ViewBuilder private var options: some View {
        @Bindable var app = app
        Section {
            Button("New Group…", systemImage: "folder.badge.plus") { newGroup() }
            Button("Import or Export…", systemImage: "square.and.arrow.down") { imports = true }
            Button("Cloud Accounts…", systemImage: "cloud") { clouds = true }
            Toggle("Show Hosts in This Network", systemImage: "bonjour", isOn: $looksNearby)
        }
        Section {
            Button(selecting ? "Stop Selecting" : "Select Several", systemImage: "checkmark.circle") { selecting.toggle(); selection = [] }
            if let group { Button("Connect All in This Group", systemImage: "rectangle.split.2x2") { connectAll(group) } }
        }
        Picker("Layout", systemImage: "square.grid.2x2", selection: $app.preferences.hostLayout) { Text("Grid").tag(HostLayout.grid); Text("List").tag(HostLayout.list) }.pickerStyle(.menu)
        Picker("Order", systemImage: "arrow.up.arrow.down", selection: $app.preferences.hostSort) { Text("My Order").tag(HostSort.custom); Text("Name").tag(HostSort.name); Text("Last Used").tag(HostSort.recent) }.pickerStyle(.menu)
        Toggle("Tags", isOn: $app.preferences.showTags)
        Toggle("Compact", isOn: $app.preferences.compact)
    }
    private func newHost() {
        var h = blankHost()
        h.groupId = group
        editedHost = .init(vaultId: app.library.group(group)?.vaultId ?? personal, id: "", value: h)
    }
    private func newGroup() {
        var g = blankGroup()
        g.parentId = group
        editedGroup = .init(vaultId: app.library.group(group)?.vaultId ?? personal, id: "", value: g)
    }
    private func connectAll(_ g: String) { window.openHosts(app.library.hosts(under: g).map(\.id), name: app.library.group(g)?.value.label ?? "") }
    private func move(_ ids: [String], to g: String?) {
        let lib = app.library
        app.change([.host, .group]) {
            for id in ids {
                if let h = lib.host(id), h.value.groupId != g {
                    var v = h.value
                    v.groupId = g
                    // A group belongs to one vault, and what is in it does too.
                    if let vault = lib.group(g)?.vaultId, vault != h.vaultId {
                        guard let new = try app.core.moveItems(fromVault: h.vaultId, ids: [id], toVault: vault).first else { continue }
                        _ = try app.core.saveHost(vaultId: vault, id: new, value: v)
                    } else { _ = try app.core.saveHost(vaultId: h.vaultId, id: id, value: v) }
                } else if let x = lib.group(id), x.id != g, lib.canMove(group: id, into: g), g == nil || lib.group(g)?.vaultId == x.vaultId {
                    var v = x.value
                    v.parentId = g
                    _ = try app.core.saveGroup(vaultId: x.vaultId, id: id, value: v)
                }
            }
        }
    }
    private var tagBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack {
                ForEach(app.library.tags, id: \.self) { t in
                    Button { if !tags.insert(t).inserted { tags.remove(t) } } label: { TagLabel(text: t, on: tags.contains(t)) }
                        .buttonStyle(.plain).contextMenu { Button("Remove Tag Everywhere…", role: .destructive) { deletedTag = t } }
                }
            }
            .padding(.horizontal, Look.side)
        }
    }
    private var welcome: some View {
        VStack(spacing: 18) {
            Badge(color: "#5F4FE0", size: 84) { Image(systemName: "server.rack") }
            Text("Add your first server").font(.title.bold())
            Text("Type an address, or bring your hosts from another app.").foregroundStyle(.secondary)
            ViewThatFits(in: .horizontal) { HStack { starts }; VStack(spacing: 10) { starts } }.buttonStyle(.bordered)
            Text("Everything stays on this device until you turn on syncing in Settings.").font(.callout).foregroundStyle(.secondary)
        }
        .multilineTextAlignment(.center).frame(maxWidth: .infinity).padding(.vertical, 60)
    }
    @ViewBuilder private var starts: some View {
        Button("New Host") { newHost() }.buttonStyle(.primary)
        Button("Import…") { imports = true }
        Button("From a Cloud Account…") { clouds = true }
    }
    @ViewBuilder private var recent: some View {
        let list = app.library.recent.prefix(4).compactMap { app.library.host($0.hostId) }
        if app.library.hosts.count > 6, !list.isEmpty { title("Recent"); layout { ForEach(list) { hostCard($0) } } }
    }
    private func card<C: View>(@ViewBuilder _ c: () -> C) -> some View {
        HStack(spacing: 14, content: c).padding(app.preferences.compact ? 8 : Look.gap).frame(maxWidth: .infinity, alignment: .leading).pressCard()
    }
    private func hostCard(_ h: HostEntry) -> some View {
        let live = window.app.sessions.contains { $0.hostId == h.id && $0.state == .connected }
        return card {
            if selecting { Image(systemName: selection.contains(h.id) ? "checkmark.circle.fill" : "circle").foregroundStyle(.tint) }
            HostIcon(host: h.value, size: app.preferences.compact ? 26 : Look.icon)
                .overlay(alignment: .bottomTrailing) {
                    if live { Circle().fill(Look.ok).stroke(Look.window, lineWidth: 2.5).frame(width: 11, height: 11).offset(x: 3, y: 3).accessibilityLabel("Connected") }
                }
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 5) {
                    Text(h.value.title).fontWeight(.semibold).lineLimit(1)
                    if h.value.favorite { Image(systemName: "star.fill").font(.caption2).foregroundStyle(Look.warn) }
                }
                if !app.preferences.compact { Text(subtitle(h)).font(.callout).monospacedDigit().foregroundStyle(Look.textSoft).lineLimit(1) }
            }
            Spacer(minLength: 0)
            if app.preferences.hostLayout == .list, app.preferences.showTags { ForEach(h.value.tags.prefix(4), id: \.self) { TagLabel(text: $0) } }
            if !selecting {
                HStack(spacing: 2) {
                    CardMenu(name: h.value.title) { hostMenu(h) }
                    FilesButton(host: h) { window.openFiles(host: h.id) }
                }
                .padding(.trailing, -6)
            }
        }
        .onTapGesture { press(h) }
        .draggable(h.id)
        .contextMenu { hostMenu(h) }
        .actsAsButton { press(h) }.accessibilityIdentifier("host-\(h.value.title)")
        .accessibilityAction(named: "Edit") { editedHost = h }
        .accessibilityAction(named: "Browse Files") { window.openFiles(host: h.id) }
    }
    private func press(_ h: HostEntry) {
        if !selecting { window.openHost(h.id) } else if !selection.insert(h.id).inserted { selection.remove(h.id) }
    }
    private func subtitle(_ h: HostEntry) -> String {
        let s = try? app.core.effectiveSettings(host: h.value).settings
        let kind = switch s?.protocol { case .mosh: "Mosh · "; case .telnet: "Telnet · "; case .serial: "Serial · "; default: "" }
        return kind + (s?.username.map { $0 + "@" } ?? "") + h.value.address + (s?.port.flatMap { $0 == 22 ? nil : ":\($0)" } ?? "")
    }
    @ViewBuilder private func hostMenu(_ h: HostEntry) -> some View {
        Button("Connect", systemImage: "terminal") { window.openHost(h.id) }
        if window.terminalTab != nil || !window.tabs.isEmpty { Button("Connect Beside the Last Terminal", systemImage: "rectangle.split.2x1") { if let t = window.tabs.last(where: { $0.terminal != nil }) { window.select(t.id); window.split(.horizontal, source: .host(h.id)) } } }
        Button("Files (SFTP)", systemImage: "folder") { window.openFiles(host: h.id) }
        Button("Dashboard", systemImage: HomeSection.dashboard.symbol) { window.showDashboard(h.id) }
        if app.monitors.hub != nil { Button("Monitor Around the Clock", systemImage: HomeSection.monitor.symbol) { window.monitorServer(h.id) } }
        if ServedHosts.isPossible {
            if ServedHosts.contains(h.id) { Button("Remove from \(ServedHosts.place)", systemImage: "folder.badge.minus") { ServedHosts.remove(h.id, app) } }
            else { Button("Show in \(ServedHosts.place)…", systemImage: "folder.badge.plus") { if ServedHosts.allows(h.id, app) { served = h } } }
        }
        Divider()
        Button("Edit…", systemImage: "pencil") { editedHost = h }.disabled(!app.library.canEdit(h.vaultId) && app.library.vault(h.vaultId)?.kind != .shared)
        Button(h.value.favorite ? "Remove Star" : "Star", systemImage: "star") { var v = h.value; v.favorite.toggle(); app.change([.host]) { _ = try app.core.saveHost(vaultId: h.vaultId, id: h.id, value: v) } }
        Button("Duplicate", systemImage: "plus.square.on.square") { var v = h.value; v.label = h.value.title + " copy"; app.change([.host]) { _ = try app.core.saveHost(vaultId: h.vaultId, id: nil, value: v) } }
        Button("Copy Address", systemImage: "doc.on.doc") { Clipboard.text = h.value.address }
        Button("Copy ssh Command", systemImage: "terminal") { Clipboard.text = command(h) }
        if let g = app.library.group(h.value.groupId) { Button("Move Out of “\(g.value.label)”", systemImage: "arrow.up.left") { move([h.id], to: g.value.parentId) } }
        VaultMoves(ids: [h.id], from: h.vaultId)
        Divider()
        Button("Delete…", systemImage: "trash", role: .destructive) { deleting = [h] }
    }
    private func command(_ h: HostEntry) -> String {
        let s = try? app.core.effectiveSettings(host: h.value).settings
        return "ssh " + (s?.port.flatMap { $0 == 22 ? nil : "-p \($0) " } ?? "") + (s?.username.map { $0 + "@" } ?? "") + h.value.address
    }
    private func groupCard(_ g: GroupEntry) -> some View {
        card {
            Badge(color: g.value.settings.colorTag ?? "#5F4FE0", size: app.preferences.compact ? 26 : Look.icon) { Image(systemName: g.value.cloudAccountId == nil ? "folder.fill" : "cloud.fill") }
            VStack(alignment: .leading, spacing: 2) { Text(g.value.label).fontWeight(.semibold).lineLimit(1); Text(Words.count(app.library.hosts(under: g.id).count, "host")).font(.callout).foregroundStyle(.secondary) }
        }
        .onTapGesture { opened = g.id }
        .draggable(g.id)
        .dropDestination(for: String.self) { ids, _ in move(ids, to: g.id); return true }
        .contextMenu {
            Button("Connect All", systemImage: "rectangle.split.2x2") { connectAll(g.id) }
            Button("Edit…", systemImage: "pencil") { editedGroup = g }
            if let p = app.library.group(g.value.parentId) { Button("Move Out of “\(p.value.label)”", systemImage: "arrow.up.left") { move([g.id], to: p.value.parentId) } }
            Button("Delete…", systemImage: "trash", role: .destructive) { deletedGroup = g }
        }
        .actsAsButton { opened = g.id }.accessibilityIdentifier("group-\(g.value.label)")
    }
    private func nearbyCard(_ f: Nearby.Found) -> some View {
        card { KindMark(symbol: "bonjour", tone: .info, size: Look.icon); Text(f.name).fontWeight(.semibold).lineLimit(1) }
            .onTapGesture { add(f) }.actsAsButton { add(f) }
    }
    private func add(_ f: Nearby.Found) {
        Task {
            guard let a = await nearby.resolve(f) else { return app.report("“\(f.name)” does not answer.") }
            var h = blankHost()
            (h.label, h.address, h.settings.port) = (f.name, a.address, a.port == 22 ? nil : a.port)
            editedHost = .init(vaultId: personal, id: "", value: h)
        }
    }
    private var selectionBar: some View {
        let list = app.library.hosts.filter { selection.contains($0.id) }
        return HStack {
            Text("\(selection.count) selected")
            Spacer()
            Button("Connect") { window.openHosts(list.map(\.id)) }
            Button("Run Command…") { window.snippetRequest = app.request(hosts: selection) }
            Button("Delete…", role: .destructive) { deleting = list }
            Button("Done") { selecting = false; selection = [] }
        }
        .buttonStyle(.bordered).padding(.horizontal, 20).padding(.vertical, 10).background(Look.panel)
    }
}

struct VaultMoves: View {
    let ids: [String]
    let from: String
    @Environment(AppModel.self) private var app
    var body: some View {
        let others = app.library.vaults.filter { $0.id != from && app.library.canEdit($0.id) }
        if !others.isEmpty {
            Menu("Copy to Vault") { ForEach(others) { v in Button(v.title) { app.change(Set(kinds)) { _ = try app.core.copyItems(fromVault: from, ids: ids, toVault: v.id) } } } }
            if app.library.canEdit(from) { Menu("Move to Vault") { ForEach(others) { v in Button(v.title) { app.change(Set(kinds)) { _ = try app.core.moveItems(fromVault: from, ids: ids, toVault: v.id) } } } } }
        }
    }
    private var kinds: [ItemKind] { [.host, .group, .key, .identity, .snippet, .snippetFolder, .portRule, .workspace, .theme] }
}
