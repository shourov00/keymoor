import Foundation
#if os(iOS)
import ActivityKit

struct SessionsAttributes: ActivityAttributes {
    struct ContentState: Codable, Hashable {
        var connected: Int
        var titles: [String]
        /// 0 to 1, while files are being copied.
        var progress: Double?
        /// iPadOS stopped the app; the terminals continue when it is opened again.
        var paused: Bool
    }
    var started: Date
}
#endif

/// The starred hosts a widget may show. Only names; everything else stays in the encrypted vault.
struct WidgetHost: Codable, Hashable, Identifiable {
    var id: String
    var name: String
    var color: String?
}
enum WidgetData {
    static let kind = "Hosts"
    private static func text(_ key: String) -> String? { Bundle.main.object(forInfoDictionaryKey: key) as? String }
    static var file: URL? {
        text("AppGroup").flatMap { FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: $0) }?.appending(path: "hosts.json")
    }
    static func read() -> [WidgetHost] { file.flatMap { try? Data(contentsOf: $0) }.flatMap { try? JSONDecoder().decode([WidgetHost].self, from: $0) } ?? [] }
    static func link(_ h: WidgetHost) -> URL { URL(string: "\(text("AppURLScheme") ?? "app")://host/\(h.id)")! }
    static var home: URL { URL(string: "\(text("AppURLScheme") ?? "app")://home")! }
}
