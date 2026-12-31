#!/usr/bin/env swift
import AppKit
import CoreGraphics
import Foundation

guard CommandLine.arguments.count == 2 else {
    fputs("Usage: generate-app-icon.swift <output.iconset>\n", stderr)
    exit(1)
}

let outputDir = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
try FileManager.default.createDirectory(at: outputDir, withIntermediateDirectories: true)

func color(_ hex: UInt32, alpha: CGFloat = 1.0) -> CGColor {
    let r = CGFloat((hex >> 16) & 0xFF) / 255.0
    let g = CGFloat((hex >> 8) & 0xFF) / 255.0
    let b = CGFloat(hex & 0xFF) / 255.0
    return CGColor(colorSpace: CGColorSpaceCreateDeviceRGB(), components: [r, g, b, alpha])!
}

func roundedRectPath(_ rect: CGRect, radius: CGFloat) -> CGPath {
    CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil)
}

func drawIcon(in ctx: CGContext, pixelSize: Int) {
    let scale = CGFloat(pixelSize) / 1024.0
    ctx.saveGState()
    ctx.scaleBy(x: scale, y: scale)
    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)

    let cs = CGColorSpaceCreateDeviceRGB()

    // Standard macOS Big Sur+ squircle safe frame
    let sqRect = CGRect(x: 100, y: 100, width: 824, height: 824)
    let sqRadius: CGFloat = 185
    let squircle = roundedRectPath(sqRect, radius: sqRadius)

    // Drop shadow underneath squircle
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -18), blur: 32, color: CGColor(gray: 0, alpha: 0.42))
    ctx.addPath(squircle)
    ctx.setFillColor(color(0x0D1117))
    ctx.fillPath()
    ctx.restoreGState()

    // Clip inside squircle for background and emblem
    ctx.saveGState()
    ctx.addPath(squircle)
    ctx.clip()

    // Slate-graphite vertical gradient
    let bgGrad = CGGradient(
        colorsSpace: cs,
        colors: [color(0x1E2530), color(0x11161E), color(0x171212)] as CFArray,
        locations: [0.0, 0.58, 1.0]
    )!
    ctx.drawLinearGradient(bgGrad, start: CGPoint(x: 512, y: 924), end: CGPoint(x: 512, y: 100), options: [])

    // Subtle ambient prism glow
    let orangeGlow = CGGradient(
        colorsSpace: cs,
        colors: [color(0xF74C00, alpha: 0.24), color(0xF74C00, alpha: 0.0)] as CFArray,
        locations: [0.0, 1.0]
    )!
    ctx.drawRadialGradient(
        orangeGlow,
        startCenter: CGPoint(x: 512, y: 540),
        startRadius: 20,
        endCenter: CGPoint(x: 512, y: 540),
        endRadius: 360,
        options: []
    )
    let skyGlow = CGGradient(
        colorsSpace: cs,
        colors: [color(0x38BDF8, alpha: 0.16), color(0x38BDF8, alpha: 0.0)] as CFArray,
        locations: [0.0, 1.0]
    )!
    ctx.drawRadialGradient(
        skyGlow,
        startCenter: CGPoint(x: 512, y: 310),
        startRadius: 12,
        endCenter: CGPoint(x: 512, y: 310),
        endRadius: 260,
        options: []
    )

    // Subtle inner rim highlight
    ctx.saveGState()
    ctx.addPath(roundedRectPath(sqRect.insetBy(dx: 3, dy: 3), radius: sqRadius - 3))
    ctx.setStrokeColor(CGColor(gray: 1.0, alpha: 0.12))
    ctx.setLineWidth(6)
    ctx.strokePath()
    ctx.restoreGState()

    // Top emblem: stylized open document / book pages (no gear teeth)
    let bookPath = CGMutablePath()
    bookPath.move(to: CGPoint(x: 276, y: 742))
    bookPath.addQuadCurve(to: CGPoint(x: 512, y: 716), control: CGPoint(x: 394, y: 780))
    bookPath.addQuadCurve(to: CGPoint(x: 748, y: 742), control: CGPoint(x: 630, y: 780))
    bookPath.addLine(to: CGPoint(x: 748, y: 546))
    bookPath.addQuadCurve(to: CGPoint(x: 512, y: 520), control: CGPoint(x: 630, y: 584))
    bookPath.addQuadCurve(to: CGPoint(x: 276, y: 546), control: CGPoint(x: 394, y: 584))
    bookPath.closeSubpath()

    ctx.saveGState()
    ctx.addPath(bookPath)
    let pageGrad = CGGradient(
        colorsSpace: cs,
        colors: [color(0x273447), color(0x18212F)] as CFArray,
        locations: [0.0, 1.0]
    )!
    ctx.clip()
    ctx.drawLinearGradient(pageGrad, start: CGPoint(x: 512, y: 780), end: CGPoint(x: 512, y: 520), options: [])
    ctx.restoreGState()

    ctx.addPath(bookPath)
    ctx.setStrokeColor(color(0xFF7B47, alpha: 0.92))
    ctx.setLineWidth(18)
    ctx.setLineJoin(.round)
    ctx.strokePath()

    // Book center spine
    ctx.move(to: CGPoint(x: 512, y: 716))
    ctx.addLine(to: CGPoint(x: 512, y: 524))
    ctx.setStrokeColor(color(0xFF7B47, alpha: 0.85))
    ctx.setLineWidth(14)
    ctx.setLineCap(.round)
    ctx.strokePath()

    // Subtle page text lines
    ctx.setStrokeColor(color(0xCBD5E1, alpha: 0.72))
    ctx.setLineWidth(16)
    ctx.setLineCap(.round)
    let pageLines: [(CGPoint, CGPoint)] = [
        (CGPoint(x: 334, y: 676), CGPoint(x: 458, y: 656)),
        (CGPoint(x: 334, y: 618), CGPoint(x: 444, y: 600)),
        (CGPoint(x: 566, y: 656), CGPoint(x: 690, y: 676)),
        (CGPoint(x: 580, y: 600), CGPoint(x: 690, y: 618)),
    ]
    for (start, end) in pageLines {
        ctx.move(to: start)
        ctx.addLine(to: end)
        ctx.strokePath()
    }

    // Middle emblem: orange-to-sky distillation prism funnel
    let prism = CGMutablePath()
    prism.move(to: CGPoint(x: 318, y: 484))
    prism.addLine(to: CGPoint(x: 706, y: 484))
    prism.addLine(to: CGPoint(x: 572, y: 374))
    prism.addLine(to: CGPoint(x: 452, y: 374))
    prism.closeSubpath()

    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -8), blur: 24, color: color(0x38BDF8, alpha: 0.35))
    ctx.addPath(prism)
    ctx.setFillColor(color(0xF74C00))
    ctx.fillPath()
    ctx.restoreGState()

    ctx.saveGState()
    ctx.addPath(prism)
    ctx.clip()
    let prismGrad = CGGradient(
        colorsSpace: cs,
        colors: [color(0xFF7B47), color(0xF74C00), color(0x38BDF8)] as CFArray,
        locations: [0.0, 0.45, 1.0]
    )!
    ctx.drawLinearGradient(prismGrad, start: CGPoint(x: 318, y: 484), end: CGPoint(x: 706, y: 374), options: [])
    ctx.restoreGState()

    // Bottom emblem: distilled summary bullets
    ctx.setFillColor(color(0x38BDF8))
    ctx.fillEllipse(in: CGRect(x: 316, y: 286, width: 42, height: 42))
    ctx.addPath(roundedRectPath(CGRect(x: 386, y: 289, width: 322, height: 36), radius: 18))
    ctx.setFillColor(color(0xF1F5F9, alpha: 0.96))
    ctx.fillPath()

    ctx.setFillColor(color(0xFF7B47))
    ctx.fillEllipse(in: CGRect(x: 316, y: 212, width: 42, height: 42))
    ctx.addPath(roundedRectPath(CGRect(x: 386, y: 215, width: 238, height: 36), radius: 18))
    ctx.setFillColor(color(0x94A3B8, alpha: 0.9))
    ctx.fillPath()

    ctx.restoreGState() // end squircle clip
    ctx.restoreGState() // end scale
}

let specs: [(name: String, pixels: Int)] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
]

for spec in specs {
    guard let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: spec.pixels,
        pixelsHigh: spec.pixels,
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .deviceRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    ), let gc = NSGraphicsContext(bitmapImageRep: rep) else {
        fputs("Failed to allocate bitmap context for \(spec.name)\n", stderr)
        exit(1)
    }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = gc
    drawIcon(in: gc.cgContext, pixelSize: spec.pixels)
    NSGraphicsContext.restoreGraphicsState()

    guard let png = rep.representation(using: .png, properties: [:]) else {
        fputs("Failed to encode PNG for \(spec.name)\n", stderr)
        exit(1)
    }
    try png.write(to: outputDir.appendingPathComponent(spec.name), options: .atomic)
}
