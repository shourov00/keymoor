import SwiftUI
import WidgetKit

@main
struct AppWidgets: WidgetBundle {
    var body: some Widget {
        HostsWidget()
        #if os(iOS)
        SessionsActivity()
        #endif
    }
}

struct HostsEntry: TimelineEntry { let date: Date; let hosts: [WidgetHost] }
struct HostsProvider: TimelineProvider {
    func placeholder(in context: Context) -> HostsEntry { .init(date: .now, hosts: [.init(id: "1", name: "web-1"), .init(id: "2", name: "database"), .init(id: "3", name: "build")]) }
    func getSnapshot(in context: Context, completion: @escaping (HostsEntry) -> Void) { completion(context.isPreview ? placeholder(in: context) : .init(date: .now, hosts: WidgetData.read())) }
    // The app reloads the widget when something changed.
    func getTimeline(in context: Context, completion: @escaping (Timeline<HostsEntry>) -> Void) { completion(.init(entries: [.init(date: .now, hosts: WidgetData.read())], policy: .never)) }
}
struct HostsWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: WidgetData.kind, provider: HostsProvider()) { HostsWidgetView(entry: $0).containerBackground(.background, for: .widget) }
            .configurationDisplayName("Hosts").description("Connects to your starred hosts with one tap.")
            .supportedFamilies([.systemSmall, .systemMedium, .systemLarge])
    }
}
struct HostsWidgetView: View {
    let entry: HostsEntry
    @Environment(\.widgetFamily) private var family
    var body: some View {
        if entry.hosts.isEmpty {
            VStack(spacing: 6) { Image(systemName: "star"); Text("Star hosts and allow widgets under Settings, Security.").font(.caption).multilineTextAlignment(.center) }.foregroundStyle(.secondary).widgetURL(WidgetData.home)
        } else if family == .systemSmall {
            // A small widget has room for one target.
            VStack(alignment: .leading) { Image(systemName: "terminal.fill").font(.title2); Spacer(); Text(entry.hosts[0].name).font(.headline).lineLimit(2) }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading).widgetURL(WidgetData.link(entry.hosts[0]))
        } else {
            let list = Array(entry.hosts.prefix(family == .systemMedium ? 6 : 14))
            LazyVGrid(columns: [.init(.flexible()), .init(.flexible())], alignment: .leading, spacing: 8) {
                ForEach(list) { h in Link(destination: WidgetData.link(h)) { Label(h.name, systemImage: "terminal").lineLimit(1).frame(maxWidth: .infinity, alignment: .leading).padding(8).background(.quaternary, in: .rect(cornerRadius: 8)) } }
            }
            .frame(maxHeight: .infinity, alignment: .top)
        }
    }
}

#if os(iOS)
struct SessionsActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: SessionsAttributes.self) { c in
            HStack {
                Image(systemName: c.state.paused ? "pause.circle" : "terminal.fill").font(.title2)
                VStack(alignment: .leading) { Text(title(c.state)).font(.headline); Text(c.state.titles.joined(separator: ", ")).font(.caption).foregroundStyle(.secondary).lineLimit(1); if let p = c.state.progress { ProgressView(value: p) } }
                Spacer()
            }
            .padding().widgetURL(WidgetData.home)
        } dynamicIsland: { c in
            DynamicIsland { DynamicIslandExpandedRegion(.center) { Text(title(c.state)) } } compactLeading: { Image(systemName: "terminal.fill") } compactTrailing: { Text("\(c.state.connected)") } minimal: { Image(systemName: "terminal.fill") }
        }
    }
    private func title(_ s: SessionsAttributes.ContentState) -> String { s.paused ? "Paused. Open to continue." : "\(s.connected) connected" }
}
#endif
