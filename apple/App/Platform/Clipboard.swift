import SwiftUI
import UniformTypeIdentifiers

@MainActor
enum Clipboard {
    #if os(macOS)
    static var text: String? {
        get { NSPasteboard.general.string(forType: .string) }
        set {
            NSPasteboard.general.clearContents()
            if let newValue { NSPasteboard.general.setString(newValue, forType: .string) }
        }
    }
    #else
    static var text: String? {
        get { UIPasteboard.general.string }
        set { UIPasteboard.general.string = newValue }
    }
    #endif
    /// Copies something secret: it does not travel to other devices and disappears after a minute.
    static func copySecret(_ t: String) {
        #if os(macOS)
        let board = NSPasteboard.general
        board.clearContents()
        board.setString(t, forType: .string)
        // Clipboard managers leave things alone that carry this mark.
        board.setString("", forType: .init("org.nspasteboard.ConcealedType"))
        let count = board.changeCount
        Task {
            try? await Task.sleep(for: .seconds(60))
            if board.changeCount == count { board.clearContents() }
        }
        #else
        UIPasteboard.general.setItems([[UTType.utf8PlainText.identifier: t]], options: [.localOnly: true, .expirationDate: Date().addingTimeInterval(60)])
        #endif
    }
    static func files() -> [URL] {
        let folder = FileManager.default.temporaryDirectory
        let name = "pasted-" + Date().formatted(.iso8601.dateSeparator(.omitted).timeSeparator(.omitted).time(includingFractionalSeconds: false)).filter { $0.isNumber || $0 == "T" } + ".png"
        #if os(macOS)
        let board = NSPasteboard.general
        if let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty { return urls }
        guard board.string(forType: .string) == nil, let i = NSImage(pasteboard: board), let t = i.tiffRepresentation, let png = NSBitmapImageRep(data: t)?.representation(using: .png, properties: [:]) else { return [] }
        #else
        let board = UIPasteboard.general
        guard !board.hasStrings, board.hasImages, let png = board.image?.pngData() else { return [] }
        #endif
        let file = folder.appending(path: name)
        return (try? png.write(to: file)) == nil ? [] : [file]
    }
}
