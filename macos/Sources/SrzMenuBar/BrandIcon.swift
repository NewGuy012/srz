import AppKit
import SwiftUI

enum BrandIcon {
    // Normalized top-left (flipped) geometry in an 18x18 unit grid, shared by AppKit and SwiftUI.
    fileprivate static let funnelPoints: [CGPoint] = [
        CGPoint(x: 3.2, y: 4.4),
        CGPoint(x: 14.8, y: 4.4),
        CGPoint(x: 10.6, y: 10.6),
        CGPoint(x: 7.4, y: 10.6),
    ]
    fileprivate static let barRect = CGRect(x: 6.2, y: 13.1, width: 5.6, height: 1.5)
    fileprivate static let strokeWidth: CGFloat = 1.4

    static func menuBarImage(busy: Bool) -> NSImage {
        let image = NSImage(size: NSSize(width: 18, height: 18), flipped: true) { _ in
            NSColor.black.setStroke()
            NSColor.black.setFill()

            let funnel = NSBezierPath()
            funnel.move(to: funnelPoints[0])
            for point in funnelPoints.dropFirst() {
                funnel.line(to: point)
            }
            funnel.close()
            funnel.lineWidth = strokeWidth
            funnel.lineJoinStyle = .round
            if busy { funnel.fill() }
            funnel.stroke()

            NSBezierPath(roundedRect: barRect, xRadius: 0.75, yRadius: 0.75).fill()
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
            funnel.move(to: CGPoint(x: BrandIcon.funnelPoints[0].x * s, y: BrandIcon.funnelPoints[0].y * s))
            for point in BrandIcon.funnelPoints.dropFirst() {
                funnel.addLine(to: CGPoint(x: point.x * s, y: point.y * s))
            }
            funnel.closeSubpath()
            context.stroke(funnel, with: primary, style: StrokeStyle(lineWidth: BrandIcon.strokeWidth * s, lineJoin: .round))

            let bar = CGRect(
                x: BrandIcon.barRect.minX * s,
                y: BrandIcon.barRect.minY * s,
                width: BrandIcon.barRect.width * s,
                height: BrandIcon.barRect.height * s
            )
            context.fill(Path(roundedRect: bar, cornerRadius: 0.75 * s), with: primary)
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
