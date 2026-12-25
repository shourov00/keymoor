import AppLogic
import SwiftUI

// Names that exist both in SwiftUI and in the app's own packages.
typealias Section = SwiftUI.Section
typealias HomeSection = AppLogic.Section
typealias Tab = AppLogic.Tab

#if os(macOS)
typealias PlatformView = NSView
typealias PlatformColor = NSColor
typealias PlatformFont = NSFont
#else
typealias PlatformView = UIView
typealias PlatformColor = UIColor
typealias PlatformFont = UIFont
#endif

/// `#RRGGBB`
struct RGB {
    let red, green, blue: UInt16
    init(_ hex: String) {
        let n = UInt32(hex.trimmingCharacters(in: .init(charactersIn: "# ")), radix: 16) ?? 0x808080
        (red, green, blue) = (UInt16(n >> 16 & 255), UInt16(n >> 8 & 255), UInt16(n & 255))
    }
    var platform: PlatformColor { PlatformColor(red: CGFloat(red) / 255, green: CGFloat(green) / 255, blue: CGFloat(blue) / 255, alpha: 1) }
    var color: Color { Color(.sRGB, red: Double(red) / 255, green: Double(green) / 255, blue: Double(blue) / 255) }
}
extension Color {
    init(hex: String) { self = RGB(hex).color }
    var hex: String {
        let r = resolve(in: EnvironmentValues())
        func part(_ f: Float) -> Int { Int((min(max(f, 0), 1) * 255).rounded()) }
        return String(format: "#%02X%02X%02X", part(r.red), part(r.green), part(r.blue))
    }
}
