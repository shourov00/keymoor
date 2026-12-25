import AppIntents
import AppLogic


struct HostEntity: AppEntity {
    static let typeDisplayRepresentation = TypeDisplayRepresentation(name: "Host")
    static let defaultQuery = HostQuery()
    let id: String
    let name: String
    var displayRepresentation: DisplayRepresentation { .init(title: "\(name)") }
}
struct HostQuery: EntityStringQuery {
    @MainActor private var all: [HostEntity] { Launcher.shared.app.map { $0.lock.isLocked ? [] : $0.library.hosts.map { .init(id: $0.id, name: $0.value.title) } } ?? [] }
    @MainActor func entities(for ids: [String]) async throws -> [HostEntity] { all.filter { ids.contains($0.id) } }
    @MainActor func entities(matching string: String) async throws -> [HostEntity] { all.filter { $0.name.localizedCaseInsensitiveContains(string) } }
    @MainActor func suggestedEntities() async throws -> [HostEntity] { all }
}
struct SnippetEntity: AppEntity {
    static let typeDisplayRepresentation = TypeDisplayRepresentation(name: "Snippet")
    static let defaultQuery = SnippetQuery()
    let id: String
    let name: String
    var displayRepresentation: DisplayRepresentation { .init(title: "\(name)") }
}
struct SnippetQuery: EntityStringQuery {
    @MainActor private var all: [SnippetEntity] { Launcher.shared.app.map { $0.lock.isLocked ? [] : $0.library.snippets.map { .init(id: $0.id, name: $0.value.label) } } ?? [] }
    @MainActor func entities(for ids: [String]) async throws -> [SnippetEntity] { all.filter { ids.contains($0.id) } }
    @MainActor func entities(matching string: String) async throws -> [SnippetEntity] { all.filter { $0.name.localizedCaseInsensitiveContains(string) } }
    @MainActor func suggestedEntities() async throws -> [SnippetEntity] { all }
}

/// The window may not be there yet when the app was just started for the intent.
@MainActor private func frontWindow() async throws -> (AppModel, WindowModel) {
    for _ in 0..<50 {
        if let app = Launcher.shared.app, let w = Launcher.shared.front ?? app.windows.first { return (app, w) }
        try await Task.sleep(for: .milliseconds(100))
    }
    throw CoreError.Failed(message: "the app has no window")
}

struct ConnectIntent: AppIntent {
    static let title: LocalizedStringResource = "Connect to Host"
    static let description = IntentDescription("Opens a terminal on a host.")
    static let openAppWhenRun = true
    @Parameter(title: "Host") var host: HostEntity
    @MainActor func perform() async throws -> some IntentResult {
        try await frontWindow().1.openHost(host.id)
        return .result()
    }
}
struct RunSnippetIntent: AppIntent {
    static let title: LocalizedStringResource = "Run Snippet on Hosts"
    static let description = IntentDescription("Runs a saved snippet and shows what each host answered.")
    static let openAppWhenRun = true
    @Parameter(title: "Snippet") var snippet: SnippetEntity
    @Parameter(title: "Hosts") var hosts: [HostEntity]
    @MainActor func perform() async throws -> some IntentResult {
        let (app, w) = try await frontWindow()
        guard let s = app.library.snippets.first(where: { $0.id == snippet.id }) else { return .result() }
        let request = app.request(hosts: Set(hosts.map(\.id)), snippet: s.value)
        if request.variables.isEmpty { app.run(request, in: w) } else { w.snippetRequest = request }
        return .result()
    }
}
struct AppShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(intent: ConnectIntent(), phrases: ["Connect to \(\.$host) with \(.applicationName)"], shortTitle: "Connect", systemImageName: "terminal")
    }
}
