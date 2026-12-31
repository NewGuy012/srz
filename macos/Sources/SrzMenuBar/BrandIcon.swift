import AppKit
import SwiftUI

enum BrandIcon {
    static func menuBarImage(busy: Bool) -> NSImage {
        let size = NSSize(width: 18, height: 18)
        let image = NSImage(size: size, flipped: false) { _ in
            let ink = NSColor.black
            ink.setStroke()
            ink.setFill()

            // Minimal distillation funnel: outlined when idle, filled when busy
            let funnel = NSBezierPath()
            funnel.move(to: NSPoint(x: 3.2, y: 13.6))
            funnel.line(to: NSPoint(x: 14.8, y: 13.6))
            funnel.line(to: NSPoint(x: 10.6, y: 7.4))
            funnel.line(to: NSPoint(x: 7.4, y: 7.4))
            funnel.close()
            funnel.lineWidth = 1.4
            funnel.lineJoinStyle = .round
            if busy {
                funnel.fill()
            }
            funnel.stroke()

            // Single distilled output line
            NSBezierPath(
                roundedRect: NSRect(x: 6.2, y: 3.4, width: 5.6, height: 1.5),
                xRadius: 0.75,
                yRadius: 0.75
            ).fill()
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = busy ? "srz (summarizing)" : "srz"
        return image
    }
}

struct BrandMark: View {
    var size: CGFloat = 18

    var body: some View {
        Canvas { context, canvasSize in
            let s = min(canvasSize.width, canvasSize.height) / 18.0
            let primary = GraphicsContext.Shading.foreground

            var funnel = Path()
            funnel.move(to: CGPoint(x: 3.2 * s, y: 4.4 * s))
            funnel.addLine(to: CGPoint(x: 14.8 * s, y: 4.4 * s))
            funnel.addLine(to: CGPoint(x: 10.6 * s, y: 10.6 * s))
            funnel.addLine(to: CGPoint(x: 7.4 * s, y: 10.6 * s))
            funnel.closeSubpath()
            context.stroke(funnel, with: primary, style: StrokeStyle(lineWidth: 1.4 * s, lineJoin: .round))

            context.fill(
                Path(roundedRect: CGRect(x: 6.2 * s, y: 13.1 * s, width: 5.6 * s, height: 1.5 * s), cornerRadius: 0.75 * s),
                with: primary
            )
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
