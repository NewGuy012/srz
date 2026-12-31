import SrzAppCore
import SwiftUI

extension View {
    @ViewBuilder
    func srzGlassSurface(cornerRadius: CGFloat, interactive: Bool = false) -> some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        if #available(macOS 26.0, *) {
            self.glassEffect(interactive ? .regular.interactive() : .regular, in: shape)
        } else {
            self
                .background(.ultraThinMaterial, in: shape)
                .overlay(shape.stroke(Color.primary.opacity(0.10), lineWidth: 0.5))
        }
    }

    @ViewBuilder
    func srzGlassCapsule(interactive: Bool = false) -> some View {
        if #available(macOS 26.0, *) {
            self.glassEffect(interactive ? .regular.interactive() : .regular, in: Capsule())
        } else {
            self
                .background(.ultraThinMaterial, in: Capsule())
                .overlay(Capsule().stroke(Color.primary.opacity(0.10), lineWidth: 0.5))
        }
    }
}

struct SrzSubtleIconButtonStyle: ButtonStyle {
    var size: CGFloat = 26

    func makeBody(configuration: Configuration) -> some View {
        HoverBody(configuration: configuration, size: size)
    }

    private struct HoverBody: View {
        let configuration: Configuration
        let size: CGFloat
        @State private var isHovered = false

        var body: some View {
            configuration.label
                .frame(width: size, height: size)
                .foregroundStyle(isHovered || configuration.isPressed ? Color.primary : Color.secondary)
                .background(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(Color.primary.opacity(configuration.isPressed ? 0.14 : (isHovered ? 0.08 : 0)))
                )
                .contentShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .onHover { isHovered = $0 }
        }
    }
}

enum SrzFormat {
    private static let isoFractional = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
    private static let isoPlain = Date.ISO8601FormatStyle(includingFractionalSeconds: false)

    static func relativeDate(_ raw: String, now: Date = .now) -> String {
        guard let date = (try? isoFractional.parse(raw)) ?? (try? isoPlain.parse(raw)) else {
            return raw
        }
        let elapsed = now.timeIntervalSince(date)
        if elapsed < 60 { return "Just now" }
        if elapsed < 3600 { return "\(Int(elapsed / 60))m ago" }
        if elapsed < 86400 { return "\(Int(elapsed / 3600))h ago" }
        if elapsed < 172_800 { return "Yesterday" }
        if elapsed < 604_800 { return "\(Int(elapsed / 86400))d ago" }
        return date.formatted(.dateTime.month(.abbreviated).day())
    }

    static func summaryMetaLine(_ summary: SummaryOutcome) -> String {
        var parts: [String] = []
        if summary.wordCount > 0 {
            let unit = summary.wordCount == 1 ? "word" : "words"
            parts.append("\(summary.wordCount) \(unit) in")
        }
        if let tps = summary.tokensPerSecond, tps > 0 {
            parts.append(String(format: "%.1f tok/s", tps))
        }
        if summary.durationMs > 0 {
            parts.append(String(format: "%.1fs", Double(summary.durationMs) / 1000.0))
        }
        return parts.joined(separator: " · ")
    }

    static func contextBadge(_ tokens: Int) -> String {
        if tokens >= 1024 {
            return "\(tokens / 1024)k"
        }
        return "\(tokens)"
    }

    static func targetSymbol(_ type: String) -> String {
        switch type {
        case "youtube": "play.rectangle.fill"
        case "web": "globe"
        case "file": "doc.text.fill"
        case "book": "book.fill"
        case "news": "newspaper.fill"
        default: "text.alignleft"
        }
    }

    static func targetTint(_ type: String) -> Color {
        switch type {
        case "youtube": .red
        case "web": .blue
        case "file": .orange
        case "book": .purple
        case "news": .teal
        default: .secondary
        }
    }
}
