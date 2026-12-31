import AppKit
import SrzAppCore
import SwiftUI

extension View {
    @ViewBuilder
    func srzGlass<S: InsettableShape>(in shape: S, interactive: Bool = false) -> some View {
        if #available(macOS 26.0, *) {
            self.glassEffect(interactive ? .regular.interactive() : .regular, in: shape)
        } else {
            self
                .background(.ultraThinMaterial, in: shape)
                .overlay(shape.stroke(Color.primary.opacity(0.10), lineWidth: 0.5))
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
        tokens >= 1024 ? "\(tokens / 1024)k" : "\(tokens)"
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

struct CopyFeedbackButton<LabelContent: View>: View {
    let text: String
    @ViewBuilder let label: (_ copied: Bool) -> LabelContent
    @State private var copied = false
    @State private var resetTask: Task<Void, Never>?

    var body: some View {
        Button {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
            copied = true
            resetTask?.cancel()
            resetTask = Task {
                try? await Task.sleep(for: .seconds(1.2))
                guard !Task.isCancelled else { return }
                copied = false
            }
        } label: {
            label(copied)
        }
        .onDisappear { resetTask?.cancel() }
    }
}

struct ActionCircleButton: View {
    let isRunning: Bool
    let canSubmit: Bool
    var size: CGFloat = 28
    var commandReturnSubmit = false
    var stopHelp = "Stop"
    var submitHelp = "Send"
    let onStop: () -> Void
    let onSubmit: () -> Void

    var body: some View {
        if isRunning {
            Button(action: onStop) {
                Image(systemName: "stop.fill")
                    .font(.system(size: size * 0.36, weight: .bold))
                    .foregroundStyle(.primary)
                    .frame(width: size, height: size)
                    .background(Color.primary.opacity(0.14), in: Circle())
            }
            .buttonStyle(.plain)
            .help(stopHelp)
        } else {
            let button = Button(action: onSubmit) {
                Image(systemName: "arrow.up")
                    .font(.system(size: size * 0.44, weight: .bold))
                    .foregroundStyle(canSubmit ? .white : .secondary)
                    .frame(width: size, height: size)
                    .background(canSubmit ? Color.accentColor : Color.primary.opacity(0.10), in: Circle())
            }
            .buttonStyle(.plain)
            .disabled(!canSubmit)
            .help(submitHelp)

            if commandReturnSubmit {
                button.keyboardShortcut(.return, modifiers: .command)
            } else {
                button
            }
        }
    }
}

struct ThinkingDisclosure: View {
    let text: String
    let isGenerating: Bool
    var idleTitle = "Thinking"
    var maxHeight: CGFloat = 90
    var fontSize: CGFloat = 11
    @State private var isExpanded = false

    var body: some View {
        if !text.isEmpty {
            DisclosureGroup(isGenerating ? "Thinking…" : idleTitle, isExpanded: $isExpanded) {
                ScrollView {
                    Text(text)
                        .font(.system(size: fontSize, design: .monospaced))
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(fontSize > 11 ? 10 : 8)
                }
                .frame(maxHeight: maxHeight)
                .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
            .font(.system(size: fontSize, weight: .medium))
            .foregroundStyle(.secondary)
        }
    }
}

struct FollowUpInputBar: View {
    @Binding var draft: String
    let isAsking: Bool
    var isDisabled = false
    var compact = true
    let onSend: () -> Void
    let onStop: () -> Void

    var body: some View {
        let ready = !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !isDisabled
        HStack(spacing: compact ? 6 : 8) {
            TextField(compact ? "Ask a follow-up…" : "Ask a grounded follow-up question…", text: $draft)
                .textFieldStyle(.plain)
                .font(.system(size: compact ? 12 : 13))
                .padding(.leading, compact ? 11 : 14)
                .padding(.vertical, compact ? 6 : 9)
                .onSubmit(onSend)
                .disabled(isAsking || isDisabled)

            ActionCircleButton(
                isRunning: isAsking,
                canSubmit: ready,
                size: compact ? 22 : 28,
                stopHelp: "Stop answering",
                submitHelp: "Ask follow-up",
                onStop: onStop,
                onSubmit: onSend
            )
            .padding(.trailing, compact ? 4 : 5)
        }
        .srzGlass(in: Capsule())
    }
}

struct ErrorBanner: View {
    let message: String
    var onDismiss: (() -> Void)?

    var body: some View {
        HStack(alignment: .top, spacing: 7) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 11))
                .foregroundStyle(.red)
                .padding(.top, 1)
            Text(message)
                .font(.system(size: 11.5))
                .foregroundStyle(.red)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let onDismiss {
                Button(action: onDismiss) {
                    Image(systemName: "xmark")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .help("Dismiss error")
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(Color.red.opacity(0.08), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }
}

struct CachedBadge: View {
    var compact = true

    var body: some View {
        Text("Cached")
            .font(.system(size: compact ? 9.5 : 10, weight: .semibold))
            .foregroundStyle(.blue)
            .padding(.horizontal, compact ? 6 : 7)
            .padding(.vertical, compact ? 1.5 : 2)
            .background(Color.blue.opacity(0.12), in: Capsule())
    }
}

struct StatusDotLabel: View {
    let color: Color
    let text: String
    var textColor: Color? = nil
    var font: Font = .caption

    var body: some View {
        HStack(spacing: 5) {
            Circle().fill(color).frame(width: 6.5, height: 6.5)
            Text(text)
                .font(font)
                .foregroundStyle(textColor ?? .secondary)
        }
    }
}

struct TargetIconTile: View {
    let targetType: String
    var size: CGFloat = 24

    var body: some View {
        let tint = SrzFormat.targetTint(targetType)
        Image(systemName: SrzFormat.targetSymbol(targetType))
            .font(.system(size: size * 0.45, weight: .medium))
            .foregroundStyle(tint)
            .frame(width: size, height: size)
            .background(tint.opacity(0.12), in: RoundedRectangle(cornerRadius: size * 0.26, style: .continuous))
    }
}
