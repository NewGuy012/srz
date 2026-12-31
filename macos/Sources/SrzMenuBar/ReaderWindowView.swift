import AppKit
import SrzAppCore
import SwiftUI

struct ReaderWindowView: View {
    @Bindable var state: AppState
    @State private var showThinking = false
    @State private var copied = false

    var body: some View {
        VStack(spacing: 0) {
            headerBar
            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let error = state.activeError {
                        Label(error, systemImage: "exclamationmark.triangle.fill")
                            .font(.callout)
                            .foregroundStyle(.red)
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(Color.red.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
                    }

                    let thinkingText = state.streamingThinking.isEmpty
                        ? (state.activeSummary?.reasoning ?? "")
                        : state.streamingThinking
                    if !thinkingText.isEmpty {
                        DisclosureGroup(
                            state.isStreaming && state.streamingMarkdown.isEmpty ? "Thinking…" : "Thinking Trace",
                            isExpanded: $showThinking
                        ) {
                            ScrollView {
                                Text(thinkingText)
                                    .font(.system(size: 11.5, design: .monospaced))
                                    .foregroundStyle(.secondary)
                                    .textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .padding(8)
                            }
                            .frame(maxHeight: 160)
                            .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 6))
                        }
                        .font(.caption.weight(.medium))
                        .foregroundStyle(.secondary)
                    }

                    let displayText = state.activeSummary?.summary ?? state.streamingMarkdown
                    if !displayText.isEmpty {
                        MarkdownView(text: displayText, fontSize: 13.5)
                    } else if state.isStreaming {
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small)
                            Text("Waiting for tokens…")
                                .foregroundStyle(.secondary)
                        }
                        .padding(.vertical, 24)
                    } else {
                        ContentUnavailableView(
                            "No Summary Open",
                            systemImage: "doc.text.magnifyingglass",
                            description: Text("Summarize a link, file, or text from the menu bar popover, or open an entry from History.")
                        )
                        .padding(.vertical, 40)
                    }

                    if state.activeSummary != nil || !state.qaMessages.isEmpty || state.isAsking {
                        Divider()
                            .padding(.top, 6)
                        qaSection
                    }
                }
                .padding(18)
            }

            if state.activeSummary != nil || !state.qaMessages.isEmpty {
                Divider()
                qaComposer
            }
        }
        .frame(minWidth: 500, minHeight: 520)
    }

    private var headerBar: some View {
        HStack(alignment: .top, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text(state.activeSummary?.title ?? (state.isStreaming ? "Summarizing…" : "srz Reader"))
                    .font(.title3.weight(.semibold))
                    .lineLimit(2)

                if let summary = state.activeSummary {
                    HStack(spacing: 8) {
                        badge(summary.targetType.uppercased())
                        if summary.cached { badge("CACHED", tint: .blue) }
                        if summary.wordCount > 0 {
                            Text("\(summary.wordCount) words")
                        }
                        if let tps = summary.tokensPerSecond, tps > 0 {
                            Text(String(format: "%.1f tok/s", tps))
                        }
                        if summary.durationMs > 0 {
                            Text(String(format: "%.1fs", Double(summary.durationMs) / 1000.0))
                        }
                    }
                    .font(.caption)
                    .foregroundStyle(.secondary)

                    if let urlString = summary.url, let url = URL(string: urlString), InputClassifier.isHTTPURL(urlString) {
                        Link(urlString, destination: url)
                            .font(.caption)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    } else if let path = summary.url, !path.isEmpty {
                        Text(path)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }
            }

            Spacer()

            HStack(spacing: 6) {
                if state.isStreaming {
                    Button("Cancel") { state.cancelSummarize() }
                        .controlSize(.small)
                } else if let summary = state.activeSummary {
                    Button {
                        state.copy(summary.summary)
                        copied = true
                        Task {
                            try? await Task.sleep(for: .seconds(1.2))
                            copied = false
                        }
                    } label: {
                        Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
                    }
                    .controlSize(.small)

                    if let id = summary.id {
                        Button {
                            state.openHTMLView(id: id)
                        } label: {
                            Label("HTML", systemImage: "safari")
                        }
                        .controlSize(.small)
                    }

                    Button {
                        state.resummarizeCurrent()
                    } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                    .help("Re-summarize (bypass cache)")
                    .controlSize(.small)
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(.bar)
    }

    private var qaSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label("Follow-up Q&A", systemImage: "bubble.left.and.bubble.right")
                    .font(.headline)
                Spacer()
                if state.chatId != nil || !state.qaMessages.isEmpty {
                    Button("New Chat") { state.resetQA() }
                        .buttonStyle(.borderless)
                        .font(.caption)
                }
            }

            ForEach(state.qaMessages) { msg in
                VStack(alignment: .leading, spacing: 4) {
                    Text(msg.role == .user ? "You" : "srz")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(msg.role == .user ? Color.accentColor : .secondary)
                    if msg.role == .assistant {
                        MarkdownView(text: msg.content, fontSize: 13)
                    } else {
                        Text(msg.content)
                            .font(.system(size: 13))
                            .textSelection(.enabled)
                    }
                }
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(
                    msg.role == .user ? Color.accentColor.opacity(0.08) : Color.primary.opacity(0.04),
                    in: RoundedRectangle(cornerRadius: 8)
                )
            }

            if state.isAsking {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.mini)
                        Text(state.streamingAnswer.isEmpty ? "Thinking…" : "Answering…")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    if !state.streamingAnswer.isEmpty {
                        MarkdownView(text: state.streamingAnswer, fontSize: 13)
                    }
                }
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 8))
            }

            if let qaError = state.qaError {
                Text(qaError)
                    .font(.caption)
                    .foregroundStyle(.red)
            }
        }
    }

    private var qaComposer: some View {
        HStack(spacing: 8) {
            TextField("Ask a grounded follow-up question…", text: $state.qaDraft)
                .textFieldStyle(.roundedBorder)
                .onSubmit { state.sendQuestion() }
                .disabled(state.isAsking || state.isStreaming)

            if state.isAsking {
                Button("Stop") { state.cancelAsk() }
                    .controlSize(.small)
            } else {
                Button("Ask") { state.sendQuestion() }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                    .disabled(state.qaDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || state.isStreaming)
            }
        }
        .padding(12)
        .background(.bar)
    }

    private func badge(_ text: String, tint: Color = .secondary) -> some View {
        Text(text)
            .font(.system(size: 10, weight: .semibold))
            .foregroundStyle(tint)
            .padding(.horizontal, 5)
            .padding(.vertical, 1.5)
            .background(tint.opacity(0.12), in: Capsule())
    }
}
