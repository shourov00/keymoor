// Made by design/build.mjs. Do not edit.
import SwiftUI

enum Look {
    /// what is active or should be pressed
    static let accent = Color(light: 0x5442DB, dark: 0xA69BFF)
    /// text on the accent
    static let onAccent = Color(light: 0xFFFFFF, dark: 0x130D38)
    /// the button that should be pressed
    static let fill = Color(light: 0x5442DB, dark: 0x6A57F0)
    /// text on that button
    static let onFill = Color(light: 0xFFFFFF, dark: 0xFFFFFF)
    /// up, connected, done
    static let ok = Color(light: 0x107044, dark: 0x3FC28A)
    static let okSoft = Color(light: 0xD5EDE1, dark: 0x11302A)
    /// slow, waiting, soon
    static let warn = Color(light: 0x8A5A00, dark: 0xE9B44C)
    static let warnSoft = Color(light: 0xF6E8C9, dark: 0x33291A)
    /// down, failed, destructive
    static let bad = Color(light: 0xB9303D, dark: 0xF2707A)
    static let badSoft = Color(light: 0xF8DDDF, dark: 0x371D23)
    static let info = Color(light: 0x1F68B3, dark: 0x6CB0EA)
    static let infoSoft = Color(light: 0xD9E7F6, dark: 0x162B3E)

    static let chart1 = Color(light: 0x0081AD, dark: 0x2FA3BF)
    static let chart2 = Color(light: 0xC4631C, dark: 0xD9772F)
    static let chart3 = Color(light: 0x7A4FB5, dark: 0x9B7BE0)

    static let tags: [(name: String, color: Color)] = [("Red", Color(light: 0xC24450, dark: 0xEF7681)), ("Orange", Color(light: 0xB4601A, dark: 0xEE9A5A)), ("Yellow", Color(light: 0x8F6A00, dark: 0xE3BE4F)), ("Green", Color(light: 0x2C7D4F, dark: 0x5DC98F)), ("Blue", Color(light: 0x2C6DB8, dark: 0x6FB2EE)), ("Purple", Color(light: 0x7A4FB5, dark: 0xB594EA)), ("Gray", Color(light: 0x5F6E75, dark: 0x94A5AD))]

    enum Paper {
        /// the sidebar, behind everything
        static let window = Color(light: 0xF1F1F4, dark: 0x141519)
        /// the page
        static let panel = Color(light: 0xFAFAFB, dark: 0x1B1C21)
        /// cards, menus, dialogs
        static let raised = Color(light: 0xFFFFFF, dark: 0x25262D)
        /// text fields
        static let field = Color(light: 0xFFFFFF, dark: 0x17181D)
        /// under the pointer
        static let hover = Color(light: 0xE8E8ED, dark: 0x30313A)
        /// borders and separators
        static let line = Color(light: 0xE0E0E6, dark: 0x33343D)
    }
    enum Radius { static let small = 6.0, medium = 10.0, large = 14.0 }
}
