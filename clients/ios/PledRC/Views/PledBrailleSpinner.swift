import SwiftUI

/// Exact 10-frame 2x3 braille "snake" spinner mirroring
/// `crates/pled-harness-gui/src/widgets/activity.rs`.
struct PledBrailleSpinner: View {
    var color: Color = PledTheme.dim
    var size: CGFloat = 13
    var live: Bool = true

    private static let dotFrames: [UInt8] = [
        0x0B, 0x19, 0x39, 0x38, 0x3C, 0x34, 0x26, 0x27, 0x07, 0x0F,
    ]

    var body: some View {
        if live {
            TimelineView(.periodic(from: .now, by: 0.1)) { context in
                let index = Int((context.date.timeIntervalSinceReferenceDate * 10.0).rounded(.down))
                let frame = ((index % Self.dotFrames.count) + Self.dotFrames.count) % Self.dotFrames.count
                brailleCanvas(mask: Self.dotFrames[frame])
            }
            .frame(width: size, height: size)
        } else {
            brailleCanvas(mask: Self.dotFrames[0])
                .frame(width: size, height: size)
        }
    }

    private func brailleCanvas(mask: UInt8) -> some View {
        Canvas { context, canvasSize in
            let w = canvasSize.width
            let h = canvasSize.height
            let pitch = min(w / 2.0, h / 3.0)
            let d = pitch * 0.62
            let ox = (w - pitch * 2.0) * 0.5 + (pitch - d) * 0.5
            let oy = (h - pitch * 3.0) * 0.5 + (pitch - d) * 0.5
            for bit in 0..<6 where (mask & (1 << bit)) != 0 {
                let col = CGFloat(bit / 3)
                let row = CGFloat(bit % 3)
                let rect = CGRect(x: ox + col * pitch, y: oy + row * pitch, width: d, height: d)
                context.fill(Path(ellipseIn: rect), with: .color(color))
            }
        }
    }
}
