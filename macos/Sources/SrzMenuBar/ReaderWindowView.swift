import AppKit
import SrzAppCore
import SwiftUI

struct ReaderWindowView: View {
    @Bindable var state: AppState
    @State private var showThinking = false
    @State private var copied = false

    var body: some View {
        Group {
            if !state.hasAnyActiveContent && state.qaMessages.isEmpty && !state.isAsking {
                VStack(spacing: 18) {
                    VStack(spacing: 8) {
                        BrandMark(size: 28)
                            .foregroundStyle(.secondary)
                        Text("Summarize Anything")
                            .font(.system(size: 20, weight: .semibold))
                        Text("Paste a URL, text, or drop a file to read and ask follow-up questions.")
                            .font(.system(size: 13))
                            .foregroundStyle(.secondary)
                            .multilineTextAlignment(.center)
                    }

                    SummarizeComposerView(state: state, autoFocus: true)
                }
                .frame(maxWidth: 620)
                .padding(.horizontal, 28)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 18) {
                        SummarizeComposerView(state: state)

                        Divider().opacity(0.35)

                        documentHeader

                        if let error = state.activeError {
                            Label(error, systemImage: "exclamationmark.triangle.fill")
                                .font(.callout)
                                .foregroundStyle(.red)
                                .padding(12)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(Color.red.opacity(0.08), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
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
                                        .padding(10)
                                }
                                .frame(maxHeight: 160)
                                .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                            }
                            .font(.caption.weight(.medium))
                            .foregroundStyle(.secondary)
                        }

                        let displayText = state.activeSummary?.summary ?? state.streamingMarkdown
                        if !displayText.isEmpty {
                            MarkdownView(text: displayText, fontSize: 14)
                        } else if state.isStreaming {
                            HStack(spacing: 8) {
                                ProgressView().controlSize(.small)
                                Text("Waiting for tokens…")
                                    .foregroundStyle(.secondary)
                            }
                            .padding(.vertical, 24)
                        }

                        if state.activeSummary != nil || !state.qaMessages.isEmpty || state.isAsking {
                            Divider()
                                .opacity(0.45)
                                .padding(.top, 8)
                            qaSection
                        }
                    }
                    .frame(maxWidth: 680, alignment: .leading)
                    .padding(.horizontal, 28)
                    .padding(.top, 24)
                    .padding(.bottom, 24)
                    .frame(maxWidth: .infinity, alignment: .center)
                }
                .safeAreaInset(edge: .bottom, spacing: 0) {
                    if state.activeSummary != nil || !state.qaMessages.isEmpty {
                        qaComposer
                    }
                }
            }
        }
        .frame(minWidth: 540, minHeight: 520)
    }

    private var documentHeader: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(state.activeSummary?.title ?? (state.isStreaming ? "Summarizing…" : "srz Reader"))
                .font(.system(size: 22, weight: .semibold))
                .fixedSize(horizontal: false, vertical: true)

            if let summary = state.activeSummary {
                HStack(spacing: 8) {
                    Image(systemName: SrzFormat.targetSymbol(summary.targetType))
                        .foregroundStyle(SrzFormat.targetTint(summary.targetType))
                    Text(summary.targetType.capitalized)
                        .foregroundStyle(.secondary)

                    let meta = SrzFormat.summaryMetaLine(summary)
                    if !meta.isEmpty {
                        Text("· \(meta)")
                            .foregroundStyle(.secondary)
                    }

                    if summary.isCached {
                        Text("Cached")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(.blue)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(Color.blue.opacity(0.12), in: Capsule())
                    }
                }
                .font(.system(size: 12))

                if let urlString = summary.url, let url = URL(string: urlString), InputClassifier.isHTTPURL(urlString) {
                    Link(urlString, destination: url)
                        .font(.system(size: 12))
                        .lineLimit(1)
                        .truncationMode(.middle)
                } else if let path = summary.url, !path.isEmpty {
                    Text(path)
                        .font(.system(size: 12))
                        .foregroundStyle(.tertiary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }

            HStack(spacing: 6) {
                if state.isStreaming {
                    Button {
                        state.cancelSummarize()
                    } label: {
                        Label("Stop", systemImage: "stop.fill")
                    }
                    .controlSize(.small)
                    .buttonStyle(.bordered)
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
                    .buttonStyle(.bordered)

                    if let id = summary.id {
                        Button {
                            state.openHTMLView(id: id)
                        } label: {
                            Label("HTML", systemImage: "safari")
                        }
                        .controlSize(.small)
                        .buttonStyle(.bordered)
                    }

                    Button {
                        state.resummarizeCurrent()
                    } label: {
                        Label("Refresh", systemImage: "arrow.clockwise")
                    }
                    .controlSize(.small)
                    .buttonStyle(.bordered)
                    .help("Re-summarize (bypass cache)")
                }
            }
            .padding(.top, 2)
        }
        .padding(.bottom, 6)
    }

    private var qaSection: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Follow-up Q&A")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(.secondary)
                Spacer()
                if state.chatId != nil || !state.qaMessages.isEmpty {
                    Button("New Chat") { state.resetQA() }
                        .buttonStyle(.plain)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }

            ForEach(state.qaMessages) { msg in
                if msg.role == .user {
                    HStack {
                        Spacer(minLength: 80)
                        Text(msg.content)
                            .font(.system(size: 13.5))
                            .textSelection(.enabled)
                            .padding(.horizontal, 14)
                            .padding(.vertical, 9)
                            .background(Color.accentColor.opacity(0.14), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    }
                } else {
                    MarkdownView(text: msg.content, fontSize: 13.5)
                        .padding(.trailing, 32)
                }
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
                        MarkdownView(text: state.streamingAnswer, fontSize: 13.5)
                    }
                }
            }

            if let qaError = state.qaError {
                Text(qaError)
                    .font(.caption)
                    .foregroundStyle(.red)
            }
        }
    }

    private var qaComposer: some View {
        let ready = !state.qaDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !state.isStreaming
        return HStack {
            HStack(spacing: 8) {
                TextField("Ask a grounded follow-up question…", text: $state.qaDraft)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13))
                    .padding(.leading, 14)
                    .padding(.vertical, 9)
                    .onSubmit { state.sendQuestion() }
                    .disabled(state.isAsking || state.isStreaming)

                if state.isAsking {
                    Button {
                        state.cancelAsk()
                    } label: {
                        Image(systemName: "stop.fill")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(.primary)
                            .frame(width: 28, height: 28)
                            .background(Color.primary.opacity(0.14), in: Circle())
                    }
                    .buttonStyle(.plain)
                    .padding(.trailing, 5)
                } else {
                    Button {
                        state.sendQuestion()
                    } label: {
                        Image(systemName: "arrow.up")
                            .font(.system(size: 12, weight: .bold))
                            .foregroundStyle(ready ? .white : .secondary)
                            .frame(width: 28, height: 28)
                            .background(ready ? Color.accentColor : Color.primary.opacity(0.10), in: Circle())
                    }
                    .buttonStyle(.plain)
                    .disabled(!ready)
                    .padding(.trailing, 5)
                }
            }
            .srzGlassCapsule()
            .frame(maxWidth: 680)
        }
        .padding(.horizontal, 24)
        .padding(.top, 8)
        .padding(.bottom, 14)
        .frame(maxWidth: .infinity)
    }
}
