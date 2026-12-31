import AppKit
import SwiftUI

enum BrandIcon {
    static func menuBarImage(busy: Bool) -> NSImage {
        let size = NSSize(width: 18, height: 18)
        let image = NSImage(size: size, flipped: false) { _ in
            let ink = NSColor.black
            let topColor = busy ? ink.withAlphaComponent(0.55) : ink

            // Two converging document bars
            topColor.setFill()
            NSBezierPath(roundedRect: NSRect(x: 2.6, y: 13.4, width: 12.8, height: 1.5), xRadius: 0.75, yRadius: 0.75).fill()
            NSBezierPath(roundedRect: NSRect(x: 4.1, y: 10.9, width: 9.8, height: 1.4), xRadius: 0.7, yRadius: 0.7).fill()

            // Distillation funnel / prism
            ink.setFill()
            ink.setStroke()
            let prism = NSBezierPath()
            prism.move(to: NSPoint(x: 4.1, y: 9.1))
            prism.line(to: NSPoint(x: 13.9, y: 9.1))
            prism.line(to: NSPoint(x: 10.6, y: 5.2))
            prism.line(to: NSPoint(x: 7.4, y: 5.2))
            prism.close()
            prism.lineWidth = 0.7
            prism.lineJoinStyle = .round
            prism.fill()
            prism.stroke()

            // Distilled bullet + summary bar
            NSBezierPath(ovalIn: NSRect(x: 4.3, y: 1.9, width: 2.1, height: 2.1)).fill()
            NSBezierPath(roundedRect: NSRect(x: 7.3, y: 2.15, width: 6.4, height: 1.6), xRadius: 0.8, yRadius: 0.8).fill()

            if busy {
                NSBezierPath(ovalIn: NSRect(x: 14.3, y: 14.3, width: 2.7, height: 2.7)).fill()
            }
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

            var topBar = Path(roundedRect: CGRect(x: 2.6 * s, y: 3.1 * s, width: 12.8 * s, height: 1.5 * s), cornerRadius: 0.75 * s)
            topBar.addRoundedRect(in: CGRect(x: 4.1 * s, y: 5.7 * s, width: 9.8 * s, height: 1.4 * s), cornerSize: CGSize(width: 0.7 * s, height: 0.7 * s))
            context.fill(topBar, with: primary)

            var prism = Path()
            prism.move(to: CGPoint(x: 4.1 * s, y: 8.9 * s))
            prism.addLine(to: CGPoint(x: 13.9 * s, y: 8.9 * s))
            prism.addLine(to: CGPoint(x: 10.6 * s, y: 12.8 * s))
            prism.addLine(to: CGPoint(x: 7.4 * s, y: 12.8 * s))
            prism.closeSubpath()
            context.fill(prism, with: primary)
            context.stroke(prism, with: primary, style: StrokeStyle(lineWidth: 0.7 * s, lineJoin: .round))

            context.fill(Path(ellipseIn: CGRect(x: 4.3 * s, y: 14.0 * s, width: 2.1 * s, height: 2.1 * s)), with: primary)
            context.fill(
                Path(roundedRect: CGRect(x: 7.3 * s, y: 14.25 * s, width: 6.4 * s, height: 1.6 * s), cornerRadius: 0.8 * s),
                with: primary
            )
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
