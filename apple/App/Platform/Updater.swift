import AppLogic
import SwiftUI
#if os(macOS)
import AppKit
#endif

/// Newer versions of the app from the releases page. Only the downloadable build has it: the App Store updates the others.
/// On a Mac the new version replaces this one and opens; an iPhone or iPad only hears of it, because the file
/// has to be signed again with the person's own Apple ID.
@MainActor @Observable
final class Updater {
    static let shared = Updater()
    enum Step: Equatable { case idle, downloading, installing, failed(String) }
    private(set) var available: AppUpdate?
    private(set) var step = Step.idle
    var hidden = false
    var busy: Bool { step == .downloading || step == .installing }
    @ObservationIgnored private var started = false

    static var enabled: Bool {
        #if DOWNLOAD
        return canUpdate() && !isDemo
        #else
        return false
        #endif
    }

    /// Looks now, then every six hours.
    func start() {
        guard Self.enabled, !started else { return }
        started = true
        Task {
            while true {
                await look()
                try? await Task.sleep(for: .seconds(6 * 3600))
            }
        }
    }

    func look(asked: Bool = false) async {
        guard Self.enabled else { return }
        #if os(macOS)
        let phone = false
        #else
        let phone = true
        #endif
        do {
            let found = try await checkUpdate(current: Product.version, phone: phone)
            if found?.version != available?.version || asked { hidden = false }
            available = found
            if asked, case .failed = step { step = .idle }
            if asked, found == nil { tell("\(Product.name) \(Product.version) is the newest version.") }
        } catch {
            if asked { tell(error.localizedDescription) }
        }
    }

    /// Only when somebody asked from the menu.
    private func tell(_ text: String) {
        #if os(macOS)
        let a = NSAlert()
        a.messageText = text
        a.runModal()
        #endif
    }

    #if os(macOS)
    func install() {
        guard let u = available, !busy else { return }
        step = .downloading
        Task {
            do {
                let folder = URL.cachesDirectory.appending(path: "Keymoor/Update")
                let dmg = try await fetchUpdate(release: u, folder: folder.path(percentEncoded: false))
                step = .installing
                try await Task.detached { try Self.swap(dmg: URL(filePath: dmg)) }.value
                NSApp.terminate(nil)
            } catch {
                step = .failed(error.localizedDescription)
            }
        }
    }

    enum Problem: LocalizedError {
        case failed(String)
        var errorDescription: String? { if case .failed(let s) = self { s } else { nil } }
    }

    @discardableResult
    nonisolated private static func run(_ tool: String, _ args: [String]) throws -> String {
        let p = Process()
        p.executableURL = URL(filePath: tool)
        p.arguments = args
        let out = Pipe()
        p.standardOutput = out
        p.standardError = out
        try p.run()
        let text = String(decoding: out.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        p.waitUntilExit()
        guard p.terminationStatus == 0 else { throw Problem.failed("\(URL(filePath: tool).lastPathComponent) failed: \(text.trimmingCharacters(in: .whitespacesAndNewlines))") }
        return text
    }

    /// Copies the new app next to this one, and leaves a helper that puts it in place once this one has quit and opens it.
    nonisolated private static func swap(dmg: URL) throws {
        let fm = FileManager.default
        let here = Bundle.main.bundleURL
        let folder = here.deletingLastPathComponent()
        guard fm.isWritableFile(atPath: folder.path(percentEncoded: false)) else {
            NSWorkspace.shared.open(dmg)
            throw Problem.failed("\(folder.path(percentEncoded: false)) cannot be changed from your account, so the new version was opened instead: drag it over the old one.")
        }
        let mount = fm.temporaryDirectory.appending(path: "keymoor-update-\(UUID().uuidString)")
        try fm.createDirectory(at: mount, withIntermediateDirectories: true)
        try run("/usr/bin/hdiutil", ["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint", mount.path(percentEncoded: false), dmg.path(percentEncoded: false)])
        defer { _ = try? run("/usr/bin/hdiutil", ["detach", "-force", mount.path(percentEncoded: false)]) }
        let new = mount.appending(path: here.lastPathComponent)
        let staged = folder.appending(path: ".\(here.deletingPathExtension().lastPathComponent)-update.app")
        try? fm.removeItem(at: staged)
        guard fm.fileExists(atPath: new.path(percentEncoded: false)) else { throw Problem.failed("The disk image has no \(here.lastPathComponent).") }
        try run("/usr/bin/ditto", [new.path(percentEncoded: false), staged.path(percentEncoded: false)])
        let script = """
            while kill -0 "$1" 2>/dev/null; do sleep 0.2; done
            rm -rf "$2" && mv "$3" "$2" && open "$2"
            """
        let p = Process()
        p.executableURL = URL(filePath: "/bin/sh")
        p.arguments = ["-c", script, "sh", String(ProcessInfo.processInfo.processIdentifier), here.path(percentEncoded: false), staged.path(percentEncoded: false)]
        try p.run()
    }
    #endif
}

/// A line at the bottom of the window while a newer version is out.
struct UpdateBanner: View {
    @State private var updater = Updater.shared
    @Environment(\.openURL) private var openURL

    var body: some View {
        if let u = updater.available, !updater.hidden {
            HStack(spacing: 10) {
                Image(systemName: "arrow.down.circle.fill").foregroundStyle(.tint)
                switch updater.step {
                case .downloading: Text("Downloading \(Product.name) \(u.version)…")
                case .installing: Text("Installing \(Product.name) \(u.version)…")
                case .failed(let why): Text(why).foregroundStyle(.secondary).lineLimit(2)
                case .idle: Text("\(Product.name) \(u.version) is out.")
                }
                Spacer(minLength: 8)
                if let page = URL(string: u.page) { Button("What’s New") { openURL(page) }.buttonStyle(.borderless) }
                #if os(macOS)
                if !updater.busy {
                    Button("Update and Restart") { updater.install() }.buttonStyle(.borderedProminent)
                } else {
                    ProgressView().controlSize(.small)
                }
                #endif
                Button { updater.hidden = true } label: { Image(systemName: "xmark") }.buttonStyle(.borderless).accessibilityLabel("Later")
            }
            .font(.callout)
            .padding(.horizontal, 14).padding(.vertical, 9)
            .background(.regularMaterial, in: .rect(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(.separator))
            .padding(12)
            .frame(maxWidth: 640)
        }
    }
}
