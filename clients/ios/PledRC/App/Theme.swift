import SwiftUI

#if canImport(UIKit)
import UIKit
#endif

/// Corner radii aligned to Pled Harness desktop GUI tokens (`crates/pled-harness-gui/src/theme/theme.rs`).
public enum PledRadii {
    public static let xs: CGFloat = 2
    public static let sm: CGFloat = 3
    public static let md: CGFloat = 4
    public static let lg: CGFloat = 6
}

/// Adaptive Pled Harness palette matching `crates/pled-harness-gui/src/theme/builtins.rs`:
/// - Dark (default): `Graphite`
/// - Light: `Pled Light`
///
/// `moss`, `sage`, `leaf`, and `wool` are reserved strictly for the woven Pled mark
/// (`assets/pled-mark.svg`) and must not be used for UI chrome.
public enum PledTheme {
    // Core neutral surfaces
    public static let background = adaptive(darkHex: 0x161616, lightHex: 0xFAFAFA)
    public static let sidebar = adaptive(darkHex: 0x121212, lightHex: 0xF3F3F3)
    public static let surface = adaptive(darkHex: 0x1A1A1A, lightHex: 0xF4F4F4)
    public static let surface2 = adaptive(darkHex: 0x1F1F1F, lightHex: 0xFFFFFF)
    public static let raised = adaptive(darkHex: 0x1D1D1D, lightHex: 0xFFFFFF)
    public static let hover = adaptive(darkHex: 0x212121, lightHex: 0xECECEC)
    public static let sel = adaptive(darkHex: 0x292929, lightHex: 0xE3E3E3)
    public static let line = adaptive(darkHex: 0x262626, lightHex: 0xE4E4E4)
    public static let lineStrong = adaptive(darkHex: 0x363636, lightHex: 0xCFCFCF)
    public static let focus = adaptive(darkHex: 0x8C8C8C, lightHex: 0x707070)

    // Ink colors
    public static let foreground = adaptive(darkHex: 0xD4D4D4, lightHex: 0x2B2B2B)
    public static let strong = adaptive(darkHex: 0xF0F0F0, lightHex: 0x111111)
    public static let dim = adaptive(darkHex: 0x8F8F8F, lightHex: 0x5F5F5F)
    public static let faint = adaptive(darkHex: 0x6F6F6F, lightHex: 0x8A8A8A)

    // Neutral monochrome accent
    public static let accent = adaptive(darkHex: 0xD9D9D9, lightHex: 0x262626)
    public static let accentText = adaptive(darkHex: 0xE8E8E8, lightHex: 0x1F1F1F)
    public static let onAccent = adaptive(darkHex: 0x141414, lightHex: 0xFAFAFA)
    public static let accentSoft = adaptive(
        darkRGBA: (255, 255, 255, 0.07),
        lightRGBA: (0, 0, 0, 0.06)
    )
    public static let accentLine = adaptive(
        darkRGBA: (255, 255, 255, 0.20),
        lightRGBA: (0, 0, 0, 0.22)
    )
    public static let softFill = accentSoft

    // Semantic status & syntax colors
    public static let green = adaptive(darkHex: 0x98C379, lightHex: 0x3D7F2A)
    public static let greenSoft = adaptive(
        darkRGBA: (152, 195, 121, 0.12),
        lightRGBA: (61, 127, 42, 0.10)
    )
    public static let red = adaptive(darkHex: 0xE46C6C, lightHex: 0xC0392F)
    public static let redSoft = adaptive(
        darkRGBA: (228, 108, 108, 0.12),
        lightRGBA: (192, 57, 47, 0.09)
    )
    public static let yellow = adaptive(darkHex: 0xF0C761, lightHex: 0x8A6300)
    public static let yellowSoft = adaptive(
        darkRGBA: (240, 199, 97, 0.11),
        lightRGBA: (196, 150, 20, 0.13)
    )
    public static let cyan = adaptive(darkHex: 0x6BB5D8, lightHex: 0x1F6F95)
    public static let cyanSoft = adaptive(
        darkRGBA: (107, 181, 216, 0.12),
        lightRGBA: (31, 111, 149, 0.09)
    )
    public static let violet = adaptive(darkHex: 0xAB9DF2, lightHex: 0x6A52C9)

    // Diff tokens
    public static let diffAdd = adaptive(darkHex: 0x14261A, lightHex: 0xE6F4E3)
    public static let diffDel = adaptive(darkHex: 0x2B1619, lightHex: 0xFBE7E6)
    public static let diffAddWord = adaptive(darkHex: 0x22492C, lightHex: 0xC3E6BC)
    public static let diffDelWord = adaptive(darkHex: 0x5A2429, lightHex: 0xF5C4C0)

    // Woven Pled mark ONLY (`assets/pled-mark.svg`) — never use for UI chrome.
    public static let moss = Color(hex: 0x30362C)
    public static let sage = Color(hex: 0xA7B67F)
    public static let leaf = Color(hex: 0xD6DCAA)
    public static let wool = Color(hex: 0xF0DEB9)

    // Backward-compatible semantic aliases
    public static let accentInk = onAccent
    public static let cta = accent
    public static let danger = red
    public static let dangerSurface = redSoft
    public static let warning = yellow
    public static let warningSurface = yellowSoft
    public static let addedBg = diffAdd
    public static let addedText = green
    public static let removedBg = diffDel
    public static let removedText = red

    private static func adaptive(darkHex: UInt32, lightHex: UInt32) -> Color {
        #if canImport(UIKit)
        Color(uiColor: UIColor { traits in
            let hex = traits.userInterfaceStyle == .light ? lightHex : darkHex
            return UIColor(hex: hex, alpha: 1.0)
        })
        #else
        Color(hex: darkHex)
        #endif
    }

    private static func adaptive(
        darkRGBA: (CGFloat, CGFloat, CGFloat, CGFloat),
        lightRGBA: (CGFloat, CGFloat, CGFloat, CGFloat)
    ) -> Color {
        #if canImport(UIKit)
        Color(uiColor: UIColor { traits in
            let (r, g, b, a) = traits.userInterfaceStyle == .light ? lightRGBA : darkRGBA
            return UIColor(red: r / 255.0, green: g / 255.0, blue: b / 255.0, alpha: a)
        })
        #else
        Color(
            .sRGB,
            red: Double(darkRGBA.0 / 255.0),
            green: Double(darkRGBA.1 / 255.0),
            blue: Double(darkRGBA.2 / 255.0),
            opacity: Double(darkRGBA.3)
        )
        #endif
    }
}

public extension Color {
    init(hex: UInt32, alpha: Double = 1.0) {
        let red = Double((hex >> 16) & 0xFF) / 255.0
        let green = Double((hex >> 8) & 0xFF) / 255.0
        let blue = Double(hex & 0xFF) / 255.0
        self.init(.sRGB, red: red, green: green, blue: blue, opacity: alpha)
    }
}

#if canImport(UIKit)
private extension UIColor {
    convenience init(hex: UInt32, alpha: CGFloat = 1.0) {
        let red = CGFloat((hex >> 16) & 0xFF) / 255.0
        let green = CGFloat((hex >> 8) & 0xFF) / 255.0
        let blue = CGFloat(hex & 0xFF) / 255.0
        self.init(red: red, green: green, blue: blue, alpha: alpha)
    }
}
#endif

public struct PledCardModifier: ViewModifier {
    public var fill: Color = PledTheme.surface
    public var border: Color = PledTheme.line
    public var cornerRadius: CGFloat = PledRadii.md

    public func body(content: Content) -> some View {
        content
            .background(fill)
            .clipShape(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .strokeBorder(border, lineWidth: 1)
            )
    }
}

public extension View {
    func pledCard(
        fill: Color = PledTheme.surface,
        border: Color = PledTheme.line,
        cornerRadius: CGFloat = PledRadii.md
    ) -> some View {
        modifier(PledCardModifier(fill: fill, border: border, cornerRadius: cornerRadius))
    }
}

/// Woven Pled brand mark matching `assets/pled-mark.svg`.
/// The ONLY view permitted to use `moss`, `sage`, `leaf`, and `wool`.
public struct PledMarkView: View {
    public var size: CGFloat = 44

    public init(size: CGFloat = 44) {
        self.size = size
    }

    public var body: some View {
        Canvas { context, canvasSize in
            let scale = min(canvasSize.width, canvasSize.height) / 256.0
            let bgRect = CGRect(x: 0, y: 0, width: 256 * scale, height: 256 * scale)
            context.fill(
                Path(roundedRect: bgRect, cornerRadius: 57 * scale, style: .continuous),
                with: .color(PledTheme.moss)
            )

            func rect(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) -> CGRect {
                CGRect(x: x * scale, y: y * scale, width: w * scale, height: h * scale)
            }

            // Leaf (#D6DCAA) main P outline with inner counter hole (even-odd)
            var leafMain = Path()
            leafMain.addPath(Path { p in
                p.move(to: CGPoint(x: 64 * scale, y: 56 * scale))
                p.addLine(to: CGPoint(x: 160 * scale, y: 56 * scale))
                p.addLine(to: CGPoint(x: 160 * scale, y: 72 * scale))
                p.addLine(to: CGPoint(x: 184 * scale, y: 72 * scale))
                p.addLine(to: CGPoint(x: 184 * scale, y: 136 * scale))
                p.addLine(to: CGPoint(x: 168 * scale, y: 136 * scale))
                p.addLine(to: CGPoint(x: 168 * scale, y: 152 * scale))
                p.addLine(to: CGPoint(x: 104 * scale, y: 152 * scale))
                p.addLine(to: CGPoint(x: 104 * scale, y: 200 * scale))
                p.addLine(to: CGPoint(x: 64 * scale, y: 200 * scale))
                p.closeSubpath()
                p.addRect(rect(104, 88, 40, 32))
            })
            context.fill(leafMain, with: .color(PledTheme.leaf), style: FillStyle(eoFill: true))

            // Sage (#A7B67F) weave tiles
            var sageTiles = Path()
            sageTiles.addRect(rect(64, 56, 40, 32))
            sageTiles.addPath(Path { p in
                p.move(to: CGPoint(x: 144 * scale, y: 72 * scale))
                p.addLine(to: CGPoint(x: 184 * scale, y: 72 * scale))
                p.addLine(to: CGPoint(x: 184 * scale, y: 104 * scale))
                p.addLine(to: CGPoint(x: 160 * scale, y: 104 * scale))
                p.addLine(to: CGPoint(x: 160 * scale, y: 88 * scale))
                p.addLine(to: CGPoint(x: 144 * scale, y: 88 * scale))
                p.closeSubpath()
            })
            sageTiles.addRect(rect(104, 120, 32, 32))
            sageTiles.addRect(rect(64, 152, 40, 32))
            context.fill(sageTiles, with: .color(PledTheme.sage))

            // Wool (#F0DEB9) weave accents
            var woolTiles = Path()
            woolTiles.addRect(rect(64, 104, 40, 16))
            woolTiles.addRect(rect(136, 56, 16, 32))
            woolTiles.addRect(rect(152, 120, 16, 16))
            woolTiles.addRect(rect(80, 136, 16, 16))
            woolTiles.addRect(rect(80, 184, 16, 16))
            context.fill(woolTiles, with: .color(PledTheme.wool))

            // Leaf (#D6DCAA) fringe
            var fringe = Path()
            fringe.addRect(rect(64, 200, 8, 8))
            fringe.addRect(rect(80, 200, 8, 16))
            fringe.addRect(rect(96, 200, 8, 8))
            context.fill(fringe, with: .color(PledTheme.leaf))
        }
        .frame(width: size, height: size)
        .accessibilityLabel("Pled")
    }
}
