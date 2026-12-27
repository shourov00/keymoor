import Foundation

enum Product {
    private static func value(_ key: String) -> String? {
        let v = (Bundle.main.object(forInfoDictionaryKey: key) as? String)?.trimmingCharacters(in: .whitespaces) ?? ""
        return v.isEmpty || v.hasPrefix("$(") ? nil : v
    }
    static let name = value("CFBundleDisplayName") ?? "Terminal"
    static let version = value("CFBundleShortVersionString") ?? ""
    static let scheme = value("AppURLScheme") ?? "app"
    static let server = value("AppAccountServer").flatMap { URL(string: "https://" + $0) }
    static let googleClient = value("AppGoogleClientID")
    static let googleScheme = value("AppGoogleURLScheme")
    static let firebaseProject = value("AppFirebaseProject")
    /// The project that everybody with this build syncs through, if there is one.
    static let sharedProject = value("AppFirebaseShared") == nil ? nil : firebaseProject
    /// Written as the Firebase console shows it.
    static var firebaseConfig: String? {
        guard let p = firebaseProject, let k = value("AppFirebaseKey") else { return nil }
        return "projectId: \"\(p)\", apiKey: \"\(k)\""
    }
    static let iCloudContainer = value("AppICloudContainer")
    #if DOWNLOAD
    static let folder = URL.applicationSupportDirectory.appending(path: "Keymoor")
    #else
    static let folder = URL.applicationSupportDirectory
    #endif
}
