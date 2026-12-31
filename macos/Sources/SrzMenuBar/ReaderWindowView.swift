import SrzAppCore
import SwiftUI

struct ReaderWindowView: View {
    @Bindable var state: AppState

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

                    if let error = state.activeError {
                        ErrorBanner(message: error) { state.activeError = nil }
                    }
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
                            ErrorBanner(message: error) { state.activeError = nil }
                        }

                        ThinkingDisclosure(
                            text: state.streamingThinking.isEmpty ? (state.activeSummary?.reasoning ?? "") : state.streamingThinking,
                            isGenerating: state.isStreaming && state.streamingMarkdown.isEmpty,
                            idleTitle: "Thinking Trace",
                            maxHeight: 160,
                            fontSize: 11.5
                        )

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
                        HStack {
                            FollowUpInputBar(
                                draft: $state.qaDraft,
                                isAsking: state.isAsking,
                                isDisabled: state.isStreaming,
                                compact: false,
                                onSend: { state.sendQuestion() },
                                onStop: { state.cancelAsk() }
                            )
                            .frame(maxWidth: 680)
                        }
                        .padding(.horizontal, 24)
                        .padding(.top, 8)
                        .padding(.bottom, 14)
                        .frame(maxWidth: .infinity)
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
                        CachedBadge(compact: false)
                    }
                }
                .font(.system(size: 12))

                if let urlString = summary.url, let url = URL(string: urlString), InputClassifier.isSafeExternalURL(url) {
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
                    CopyFeedbackButton(text: summary.summary) { copied in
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

                    if state.canResummarize {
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
}
