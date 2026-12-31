import AppKit
import SrzAppCore
import SwiftUI

struct MarkdownView: View {
    let text: String
    var fontSize: CGFloat = 13

    var body: some View {
        let blocks = MarkdownParser.parse(text)
        VStack(alignment: .leading, spacing: 9) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                blockView(block)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .textSelection(.enabled)
    }

    @ViewBuilder
    private func blockView(_ block: MarkdownBlock) -> some View {
        switch block {
        case .heading(let level, let content):
            VStack(alignment: .leading, spacing: 4) {
                Text(inlineAttributed(content))
                    .font(.system(size: headingSize(level), weight: level <= 2 ? .semibold : .medium))
                    .fixedSize(horizontal: false, vertical: true)
                if level <= 2 {
                    Divider()
                        .opacity(0.28)
                }
            }
            .padding(.top, level == 1 ? 10 : (level == 2 ? 8 : 5))

        case .paragraph(let content):
            Text(inlineAttributed(content))
                .font(.system(size: fontSize))
                .lineSpacing(3)
                .fixedSize(horizontal: false, vertical: true)

        case .bulletList(let items):
            VStack(alignment: .leading, spacing: 5) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("•")
                            .font(.system(size: fontSize, weight: .semibold))
                            .foregroundStyle(.tertiary)
                            .frame(width: 8, alignment: .center)
                        Text(inlineAttributed(item))
                            .font(.system(size: fontSize))
                            .lineSpacing(2.5)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(.leading, 2)
                }
            }

        case .orderedList(let items):
            VStack(alignment: .leading, spacing: 5) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    HStack(alignment: .firstTextBaseline, spacing: 7) {
                        Text("\(item.number).")
                            .font(.system(size: fontSize, weight: .medium).monospacedDigit())
                            .foregroundStyle(.tertiary)
                            .frame(minWidth: 18, alignment: .trailing)
                        Text(inlineAttributed(item.text))
                            .font(.system(size: fontSize))
                            .lineSpacing(2.5)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }

        case .blockquote(let content):
            HStack(alignment: .top, spacing: 10) {
                RoundedRectangle(cornerRadius: 1.5)
                    .fill(Color.accentColor.opacity(0.55))
                    .frame(width: 2.5)
                Text(inlineAttributed(content))
                    .font(.system(size: fontSize))
                    .lineSpacing(2.5)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.vertical, 3)

        case .codeBlock(let language, let code):
            CodeBlockView(language: language, code: code, fontSize: max(11, fontSize - 1.5))

        case .divider:
            Divider()
                .opacity(0.5)
                .padding(.vertical, 4)
        }
    }

    private func headingSize(_ level: Int) -> CGFloat {
        switch level {
        case 1: fontSize + 5
        case 2: fontSize + 3
        case 3: fontSize + 1.5
        default: fontSize + 0.5
        }
    }

    private func inlineAttributed(_ raw: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace
        )
        if let parsed = try? AttributedString(markdown: raw, options: options) {
            return parsed
        }
        return AttributedString(raw)
    }
}

private struct CodeBlockView: View {
    let language: String?
    let code: String
    let fontSize: CGFloat
    @State private var copied = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 9, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(language?.isEmpty == false ? language! : "code")
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(.tertiary)
                Spacer()
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(code, forType: .string)
                    copied = true
                    Task {
                        try? await Task.sleep(for: .seconds(1.2))
                        copied = false
                    }
                } label: {
                    Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
                        .font(.system(size: 10.5))
                }
                .buttonStyle(.plain)
                .foregroundStyle(copied ? .green : .secondary)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(Color.primary.opacity(0.035))

            ScrollView(.horizontal, showsIndicators: true) {
                Text(code)
                    .font(.system(size: fontSize, design: .monospaced))
                    .textSelection(.enabled)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 9)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .background(.ultraThinMaterial, in: shape)
        .overlay(shape.stroke(Color.primary.opacity(0.09), lineWidth: 0.5))
    }
}
