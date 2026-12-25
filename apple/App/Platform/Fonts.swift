import CoreText
import SwiftUI

@MainActor @Observable
final class Fonts {
    static let shared = Fonts()
    private(set) var names: [String] = []
    private let folder = Product.folder.appending(path: "Fonts")

    init() {
        for f in (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? [] { CTFontManagerRegisterFontsForURL(f as CFURL, .process, nil) }
        refresh()
    }
    private func refresh() {
        #if os(macOS)
        let all = NSFontManager.shared.availableFontFamilies.filter { name in
            guard let f = NSFontManager.shared.font(withFamily: name, traits: [], weight: 5, size: 12) else { return false }
            return f.isFixedPitch || f.advancement(forGlyph: f.glyph(withName: "i")).width == f.advancement(forGlyph: f.glyph(withName: "M")).width
        }
        #else
        let all = UIFont.familyNames.filter { name in
            guard let f = UIFont.fontNames(forFamilyName: name).first.flatMap({ UIFont(name: $0, size: 12) }) else { return false }
            return f.fontDescriptor.symbolicTraits.contains(.traitMonoSpace)
        }
        #endif
        names = all.filter { !$0.hasPrefix(".") && !$0.localizedCaseInsensitiveContains("emoji") }.sorted()
    }
    func add(_ file: URL) throws {
        let opened = file.startAccessingSecurityScopedResource()
        defer { if opened { file.stopAccessingSecurityScopedResource() } }
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let to = folder.appending(path: file.lastPathComponent)
        if FileManager.default.fileExists(atPath: to.path) { try FileManager.default.removeItem(at: to) }
        try FileManager.default.copyItem(at: file, to: to)
        var error: Unmanaged<CFError>?
        if !CTFontManagerRegisterFontsForURL(to as CFURL, .process, &error) {
            try? FileManager.default.removeItem(at: to)
            throw error!.takeRetainedValue() as Error
        }
        refresh()
    }
    static func font(_ family: String, size: Double) -> PlatformFont {
        let plain = PlatformFont.monospacedSystemFont(ofSize: size, weight: .regular)
        guard !family.isEmpty else { return plain }
        #if os(macOS)
        return NSFontManager.shared.font(withFamily: family, traits: [], weight: 5, size: size) ?? NSFont(name: family, size: size) ?? plain
        #else
        let names = UIFont.fontNames(forFamilyName: family)
        return UIFont(name: names.first { $0.hasSuffix("-Regular") } ?? names.first ?? family, size: size) ?? plain
        #endif
    }
}
