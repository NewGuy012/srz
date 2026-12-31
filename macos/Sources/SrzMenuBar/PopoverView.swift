import AppKit
import SrzAppCore
import SwiftUI

struct PopoverView: View {
    static let popoverWidth: CGFloat = 380
    static let minHeight: CGFloat = 292
    static let maxHeight: CGFloat = 612

    @Bindable var state: AppState
    @State private var hoveredRecentId: Int64?
    @State private var quitHovered = false

    static func preferredHeight(for state: AppState) -> CGFloat {
        switch state.route {
        case .history:
            return 492
        case .settings:
            return state.doctorReport == nil ? 520 : 596
        case .home:
            if state.hasAnyActiveContent {
                return 592
            }
            let rowCount = min(state.historyItems.count, 3)
            var target = rowCount == 0 ? minHeight : (264 + CGFloat(rowCount) * 44)
            if state.activeError != nil { target += 44 }
            if state.pendingClarification != nil { target += 38 }
            if state.inputMode == .book { target += 34 }
            if state.inputMode == .news, !(state.configSnapshot?.feedBundles.isEmpty ?? true) { target += 34 }
            return min(max(target, minHeight), maxHeight)
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            headerBar

            Group {
                switch state.route {
                case .home:
                    homeContent
                case .history:
                    HistoryView(state: state)
                case .settings:
                    SettingsView(state: state)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            footerBar
        }
        .frame(width: Self.popoverWidth)
        .onAppear { state.bootstrap() }
        .onChange(of: state.inputFocusToken) { _, _ in state.route = .home }
        .onChange(of: state.route) { _, newRoute in
            if newRoute == .history {
                Task { await state.loadHistory() }
            }
            pushTargetHeight()
        }
        .onChange(of: state.hasAnyActiveContent) { _, _ in pushTargetHeight() }
        .onChange(of: state.activeError != nil) { _, _ in pushTargetHeight() }
        .onChange(of: state.pendingClarification != nil) { _, _ in pushTargetHeight() }
        .onChange(of: state.inputMode) { _, _ in pushTargetHeight() }
        .onChange(of: state.historyItems.count) { _, _ in pushTargetHeight() }
        .onChange(of: state.doctorReport != nil) { _, _ in pushTargetHeight() }
    }

    private func pushTargetHeight() {
        state.onPreferredHeightChange?(Self.preferredHeight(for: state))
    }

    // MARK: - Header & Footer

    @ViewBuilder
    private var headerBar: some View {
        switch state.route {
        case .home:
            homeHeader
        case .history:
            pushedHeader(title: "History") {
                Button {
                    Task { await state.loadHistory() }
                } label: {
                    if state.isLoadingHistory {
                        ProgressView().controlSize(.mini)
                    } else {
                        Image(systemName: "arrow.clockwise")
                            .font(.system(size: 11.5, weight: .medium))
                    }
                }
                .buttonStyle(SrzSubtleIconButtonStyle())
                .help("Reload history")
            }
        case .settings:
            pushedHeader(title: "Settings") {
                Color.clear.frame(width: 26, height: 26)
            }
        }
    }

    private var homeHeader: some View {
        HStack(spacing: 6) {
            modelSelector

            if case .unreachable = state.serverState, state.llamaAppInstalled {
                Button("Open Llama") { state.openLlamaApp() }
                    .buttonStyle(.plain)
                    .font(.system(size: 10.5, weight: .medium))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .srzGlass(in: Capsule(), interactive: true)
            }

            Spacer(minLength: 4)

            if case .unreachable = state.serverState {
                Button {
                    Task { await state.refreshBackend() }
                } label: {
                    Image(systemName: "arrow.clockwise")
                        .font(.system(size: 11.5, weight: .medium))
                }
                .buttonStyle(SrzSubtleIconButtonStyle())
                .help("Retry connection")
            }

            Button {
                state.route = .history
            } label: {
                Image(systemName: "clock.arrow.circlepath")
                    .font(.system(size: 12.5, weight: .medium))
            }
            .buttonStyle(SrzSubtleIconButtonStyle())
            .help("History")

            Button {
                state.onRequestPopOut?()
            } label: {
                Image(systemName: "arrow.up.left.and.arrow.down.right")
                    .font(.system(size: 11.5, weight: .medium))
            }
            .buttonStyle(SrzSubtleIconButtonStyle())
            .help("Pop out Reader window")

            Button {
                state.route = .settings
            } label: {
                Image(systemName: "gearshape")
                    .font(.system(size: 12.5, weight: .medium))
            }
            .buttonStyle(SrzSubtleIconButtonStyle())
            .keyboardShortcut(",", modifiers: .command)
            .help("Settings (⌘,)")
        }
        .padding(.horizontal, 12)
        .frame(height: 44)
    }

    private var footerBar: some View {
        VStack(spacing: 0) {
            Divider().opacity(0.35)
            HStack {
                Text(state.srzVersion ?? "srz")
                    .font(.system(size: 10.5))
                    .foregroundStyle(.tertiary)
                Spacer()
                Button {
                    NSApplication.shared.terminate(nil)
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "power")
                            .font(.system(size: 10, weight: .semibold))
                        Text("Quit")
                            .font(.system(size: 11.5, weight: .medium))
                    }
                    .foregroundStyle(Color.red)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3.5)
                    .background(
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .fill(Color.red.opacity(quitHovered ? 0.22 : 0.11))
                    )
                    .contentShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                }
                .buttonStyle(.plain)
                .keyboardShortcut("q", modifiers: .command)
                .onHover { quitHovered = $0 }
                .help("Quit srz (⌘Q)")
            }
            .padding(.horizontal, 12)
            .frame(height: 32)
        }
    }

    private func pushedHeader<Trailing: View>(title: String, @ViewBuilder trailing: () -> Trailing) -> some View {
        HStack(spacing: 6) {
            Button {
                state.route = .home
            } label: {
                HStack(spacing: 3) {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 11, weight: .semibold))
                    Text("Back")
                        .font(.system(size: 12.5, weight: .medium))
                }
                .foregroundStyle(.secondary)
                .padding(.horizontal, 6)
                .padding(.vertical, 4)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            Spacer()

            Text(title)
                .font(.system(size: 12.5, weight: .semibold))

            Spacer()

            trailing()
        }
        .padding(.horizontal, 10)
        .frame(height: 44)
    }

    @ViewBuilder
    private var modelSelector: some View {
        switch state.serverState {
        case .checking:
            StatusDotLabel(color: .orange, text: "Connecting…", font: .system(size: 12, weight: .medium))
                .padding(.horizontal, 6)
        case .unreachable(let msg):
            StatusDotLabel(color: .red, text: "Offline", textColor: .red, font: .system(size: 12, weight: .medium))
                .padding(.horizontal, 6)
                .help("Unreachable: \(msg)")
        case .connected(let models, _):
            Menu {
                Button {
                    state.selectModel("")
                } label: {
                    let isAuto = InputClassifier.trimmedNonEmpty(state.modelOverride) == nil
                    Label("Auto-detect", systemImage: isAuto ? "checkmark" : "wand.and.stars")
                }

                if !models.isEmpty {
                    Divider()
                    ForEach(models) { model in
                        Button {
                            state.selectModel(model.id)
                        } label: {
                            let selected = state.modelOverride == model.id
                            Label(modelMenuTitle(model), systemImage: selected ? "checkmark" : (model.isLoaded ? "circle.fill" : "cpu"))
                        }
                    }
                }
            } label: {
                HStack(spacing: 6) {
                    Circle().fill(.green).frame(width: 6.5, height: 6.5)
                    Text(state.preferredModelLabel)
                        .font(.system(size: 12.5, weight: .semibold))
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Image(systemName: "chevron.down")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(.secondary)
                }
                .padding(.horizontal, 9)
                .padding(.vertical, 5)
                .srzGlass(in: Capsule(), interactive: true)
                .contentShape(Capsule())
            }
            .menuStyle(.button)
            .buttonStyle(.plain)
            .menuIndicator(.hidden)
            .fixedSize(horizontal: true, vertical: true)
            .help("Connected to \(state.effectiveEndpoint) (\(models.count) model\(models.count == 1 ? "" : "s"))")
        }
    }

    private func modelMenuTitle(_ model: ModelInfo) -> String {
        var meta: [String] = []
        if let detail = model.displayDetail { meta.append(detail) }
        if let ctx = model.contextWindow { meta.append(SrzFormat.contextBadge(ctx)) }
        if model.isLoaded { meta.append("Loaded") }
        return meta.isEmpty ? model.displayName : "\(model.displayName)  ·  \(meta.joined(separator: " · "))"
    }

    // MARK: - Home Route

    private var homeContent: some View {
        VStack(alignment: .leading, spacing: 12) {
            SummarizeComposerView(state: state, focusTrigger: state.inputFocusToken, autoFocus: true)

            if let error = state.activeError {
                ErrorBanner(message: error) { state.activeError = nil }
            }

            if state.hasAnyActiveContent {
                resultSection
            } else {
                recentSection
            }
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 12)
    }

    private var recentSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("RECENT")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .tracking(0.6)
                Spacer()
                if state.historyItems.count > 3 {
                    Button("View all history") {
                        state.route = .history
                    }
                    .buttonStyle(.plain)
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, 4)

            if state.historyItems.isEmpty {
                Text(state.isLoadingHistory ? "Loading recent summaries…" : "Drop a link, PDF, or text above to start.")
                    .font(.system(size: 12))
                    .foregroundStyle(.tertiary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 4)
                    .padding(.vertical, 6)
            } else {
                VStack(spacing: 2) {
                    ForEach(state.historyItems.prefix(3)) { item in
                        recentRow(item)
                    }
                }
            }
        }
    }

    private func recentRow(_ item: HistoryEntry) -> some View {
        let hovered = hoveredRecentId == item.id
        return HStack(spacing: 9) {
            TargetIconTile(targetType: item.targetType, size: 24)

            VStack(alignment: .leading, spacing: 1) {
                Text(item.title)
                    .font(.system(size: 12.5, weight: .medium))
                    .lineLimit(1)
                Text("\(item.style.capitalized) · \(SrzFormat.relativeDate(item.createdAt))")
                    .font(.system(size: 10.5))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }

            Spacer()

            if hovered {
                Image(systemName: "chevron.right")
                    .font(.system(size: 9.5, weight: .semibold))
                    .foregroundStyle(.tertiary)
            }
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 5)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(hovered ? Color.primary.opacity(0.06) : Color.clear)
        )
        .contentShape(Rectangle())
        .onHover { hoveredRecentId = $0 ? item.id : (hoveredRecentId == item.id ? nil : hoveredRecentId) }
        .onTapGesture {
            Task { await state.openHistoryItem(id: item.id, popOut: false) }
        }
    }

    // MARK: - Streaming / Result View

    private var resultSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Divider().opacity(0.45)

            HStack(spacing: 6) {
                Text(state.activeSummary?.title ?? "Generating…")
                    .font(.system(size: 13.5, weight: .semibold))
                    .lineLimit(1)

                if state.activeSummary?.isCached == true {
                    CachedBadge(compact: true)
                }

                Spacer()

                if let summary = state.activeSummary {
                    CopyFeedbackButton(text: summary.summary) { copied in
                        Image(systemName: copied ? "checkmark" : "doc.on.doc")
                            .font(.system(size: 11))
                    }
                    .buttonStyle(SrzSubtleIconButtonStyle(size: 23))
                    .help("Copy summary Markdown")

                    if let id = summary.id {
                        Button {
                            state.openHTMLView(id: id)
                        } label: {
                            Image(systemName: "safari")
                                .font(.system(size: 11))
                        }
                        .buttonStyle(SrzSubtleIconButtonStyle(size: 23))
                        .help("Open styled HTML view")
                    }

                    Button {
                        state.onRequestPopOut?()
                    } label: {
                        Image(systemName: "arrow.up.left.and.arrow.down.right")
                            .font(.system(size: 10.5))
                    }
                    .buttonStyle(SrzSubtleIconButtonStyle(size: 23))
                    .help("Expand to Reader window")
                }

                Button {
                    state.clearActiveSummary()
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 10.5, weight: .semibold))
                }
                .buttonStyle(SrzSubtleIconButtonStyle(size: 23))
                .help("Dismiss summary")
            }

            ThinkingDisclosure(
                text: state.streamingThinking.isEmpty ? (state.activeSummary?.reasoning ?? "") : state.streamingThinking,
                isGenerating: state.isStreaming && state.streamingMarkdown.isEmpty,
                idleTitle: "Thinking",
                maxHeight: 90,
                fontSize: 11
            )

            ScrollView {
                let previewText = state.activeSummary?.summary ?? state.streamingMarkdown
                if !previewText.isEmpty {
                    MarkdownView(text: previewText, fontSize: 12.5)
                        .padding(.trailing, 4)
                        .padding(.bottom, 6)
                } else if state.isStreaming {
                    HStack(spacing: 7) {
                        ProgressView().controlSize(.mini)
                        Text("Waiting for tokens…")
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 8)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .layoutPriority(1)

            if let summary = state.activeSummary {
                let meta = SrzFormat.summaryMetaLine(summary)
                if !meta.isEmpty {
                    Text(meta)
                        .font(.system(size: 10.5))
                        .foregroundStyle(.tertiary)
                }

                if !state.qaMessages.isEmpty || state.isAsking {
                    VStack(alignment: .leading, spacing: 5) {
                        ForEach(state.qaMessages.suffix(2)) { msg in
                            HStack(alignment: .top, spacing: 5) {
                                Text(msg.role == .user ? "You" : "srz")
                                    .font(.system(size: 10.5, weight: .semibold))
                                    .foregroundStyle(msg.role == .user ? Color.accentColor : .secondary)
                                    .frame(width: 24, alignment: .leading)
                                Text(msg.content)
                                    .font(.system(size: 11.5))
                                    .lineLimit(msg.role == .user ? 2 : 4)
                                    .textSelection(.enabled)
                            }
                        }
                        if state.isAsking {
                            Text(state.streamingAnswer.isEmpty ? "Thinking…" : state.streamingAnswer)
                                .font(.system(size: 11.5))
                                .foregroundStyle(.secondary)
                                .lineLimit(4)
                        }
                    }
                    .padding(.vertical, 2)
                }

                FollowUpInputBar(
                    draft: $state.qaDraft,
                    isAsking: state.isAsking,
                    compact: true,
                    onSend: { state.sendQuestion() },
                    onStop: { state.cancelAsk() }
                )

                if let qaError = state.qaError {
                    Text(qaError)
                        .font(.caption2)
                        .foregroundStyle(.red)
                }
            }
        }
    }
}
