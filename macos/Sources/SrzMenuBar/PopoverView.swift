import AppKit
import SrzAppCore
import SwiftUI

struct PopoverView: View {
    static let popoverWidth: CGFloat = 380
    static let minHeight: CGFloat = 292
    static let maxHeight: CGFloat = 612

    @Bindable var state: AppState
    @State private var showThinking = false
    @State private var copiedSummary = false
    @State private var hoveredHistoryId: Int64?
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
            let target = rowCount == 0 ? minHeight : (264 + CGFloat(rowCount) * 44)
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
                    historyContent
                case .settings:
                    SettingsWindowView(state: state)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            footerBar
        }
        .frame(width: Self.popoverWidth)
        .onAppear {
            state.bootstrap()
        }
        .onChange(of: state.inputFocusToken) { _, _ in
            state.route = .home
        }
        .onChange(of: state.route) { _, newRoute in
            if newRoute == .history {
                Task { await state.loadHistory() }
            }
            pushTargetHeight()
        }
        .onChange(of: state.hasAnyActiveContent) { _, _ in pushTargetHeight() }
        .onChange(of: state.historyItems.count) { _, _ in pushTargetHeight() }
        .onChange(of: state.doctorReport != nil) { _, _ in pushTargetHeight() }
    }

    private func pushTargetHeight() {
        state.onPreferredHeightChange?(Self.preferredHeight(for: state))
    }

    // MARK: - Header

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
                    .srzGlassCapsule(interactive: true)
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
            HStack(spacing: 6) {
                Circle().fill(.orange).frame(width: 6.5, height: 6.5)
                Text("Connecting…")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, 6)
        case .unreachable(let msg):
            HStack(spacing: 6) {
                Circle().fill(.red).frame(width: 6.5, height: 6.5)
                Text("Offline")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(.red)
            }
            .padding(.horizontal, 6)
            .help("Unreachable: \(msg)")
        case .connected(let models, _):
            Menu {
                Button {
                    state.modelOverride = ""
                    Task { await state.refreshBackend() }
                } label: {
                    let isAuto = InputClassifier.trimmedNonEmpty(state.modelOverride) == nil
                    Label("Auto-detect", systemImage: isAuto ? "checkmark" : "wand.and.stars")
                }

                if !models.isEmpty {
                    Divider()
                    ForEach(models) { model in
                        Button {
                            state.modelOverride = model.id
                            Task { await state.refreshBackend() }
                        } label: {
                            let selected = state.modelOverride == model.id
                            Label(modelMenuTitle(model), systemImage: selected ? "checkmark" : (model.isLoaded ? "circle.fill" : "cpu"))
                        }
                    }
                }
            } label: {
                HStack(spacing: 6) {
                    Circle()
                        .fill(.green)
                        .frame(width: 6.5, height: 6.5)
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
                .srzGlassCapsule(interactive: true)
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
                HStack(alignment: .top, spacing: 7) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(.red)
                        .padding(.top, 1)
                    Text(error)
                        .font(.system(size: 11.5))
                        .foregroundStyle(.red)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Button {
                        state.activeError = nil
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 9, weight: .semibold))
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .background(Color.red.opacity(0.08), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            }

            if state.isStreaming || state.activeSummary != nil || !state.streamingMarkdown.isEmpty {
                resultSection
            } else {
                recentSection
            }
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 12)
    }

    // MARK: - Idle Recent Items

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
        let hovered = hoveredHistoryId == item.id
        return HStack(spacing: 9) {
            Image(systemName: SrzFormat.targetSymbol(item.targetType))
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(SrzFormat.targetTint(item.targetType))
                .frame(width: 24, height: 24)
                .background(SrzFormat.targetTint(item.targetType).opacity(0.12), in: RoundedRectangle(cornerRadius: 6, style: .continuous))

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
        .onHover { hoveredHistoryId = $0 ? item.id : (hoveredHistoryId == item.id ? nil : hoveredHistoryId) }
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
                    Text("Cached")
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(.blue)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1.5)
                        .background(Color.blue.opacity(0.12), in: Capsule())
                }

                Spacer()

                if let summary = state.activeSummary {
                    Button {
                        state.copy(summary.summary)
                        copiedSummary = true
                        Task {
                            try? await Task.sleep(for: .seconds(1.2))
                            copiedSummary = false
                        }
                    } label: {
                        Image(systemName: copiedSummary ? "checkmark" : "doc.on.doc")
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

            let thinkingText = state.streamingThinking.isEmpty
                ? (state.activeSummary?.reasoning ?? "")
                : state.streamingThinking
            if !thinkingText.isEmpty {
                DisclosureGroup(
                    state.isStreaming && state.streamingMarkdown.isEmpty ? "Thinking…" : "Thinking",
                    isExpanded: $showThinking
                ) {
                    ScrollView {
                        Text(thinkingText)
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(.secondary)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(8)
                    }
                    .frame(maxHeight: 90)
                    .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.secondary)
            }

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

                HStack(spacing: 6) {
                    TextField("Ask a follow-up…", text: $state.qaDraft)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12))
                        .padding(.leading, 11)
                        .padding(.vertical, 6)
                        .onSubmit { state.sendQuestion() }
                        .disabled(state.isAsking)

                    if state.isAsking {
                        Button {
                            state.cancelAsk()
                        } label: {
                            Image(systemName: "stop.fill")
                                .font(.system(size: 8.5, weight: .bold))
                                .foregroundStyle(.primary)
                                .frame(width: 22, height: 22)
                                .background(Color.primary.opacity(0.14), in: Circle())
                        }
                        .buttonStyle(.plain)
                        .padding(.trailing, 4)
                    } else {
                        let ready = !state.qaDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        Button {
                            state.sendQuestion()
                        } label: {
                            Image(systemName: "arrow.up")
                                .font(.system(size: 10, weight: .bold))
                                .foregroundStyle(ready ? .white : .secondary)
                                .frame(width: 22, height: 22)
                                .background(ready ? Color.accentColor : Color.primary.opacity(0.10), in: Circle())
                        }
                        .buttonStyle(.plain)
                        .disabled(!ready)
                        .padding(.trailing, 4)
                    }
                }
                .srzGlassCapsule()

                if let qaError = state.qaError {
                    Text(qaError)
                        .font(.caption2)
                        .foregroundStyle(.red)
                }
            }
        }
    }

    // MARK: - History Route

    private var historyContent: some View {
        VStack(spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 11.5))
                    .foregroundStyle(.tertiary)
                TextField("Search summaries…", text: $state.searchQuery)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12.5))
                    .onChange(of: state.searchQuery) { _, _ in
                        state.scheduleSearch()
                    }
                if !state.searchQuery.isEmpty {
                    Button {
                        state.searchQuery = ""
                        state.searchResults = []
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 11.5))
                            .foregroundStyle(.tertiary)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .srzGlassCapsule()
            .padding(.horizontal, 12)

            if let err = state.historyError {
                Text(err)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 14)
            }

            ScrollView {
                LazyVStack(spacing: 3) {
                    let query = state.searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !query.isEmpty {
                        if state.searchResults.isEmpty {
                            Text("No matches for \"\(query)\".")
                                .font(.system(size: 12))
                                .foregroundStyle(.secondary)
                                .padding(.vertical, 24)
                        } else {
                            ForEach(state.searchResults) { res in
                                historyRow(
                                    id: res.id,
                                    title: res.title,
                                    targetType: res.targetType,
                                    subtitle: res.snippet,
                                    meta: SrzFormat.relativeDate(res.createdAt),
                                    tags: res.tags ?? []
                                )
                            }
                        }
                    } else if state.historyItems.isEmpty {
                        Text(state.isLoadingHistory ? "Loading history…" : "No summaries yet.")
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                            .padding(.vertical, 24)
                    } else {
                        ForEach(state.historyItems) { item in
                            let modelName = ModelInfo.formatDisplayName(item.model).name
                            let subtitle = "\(modelName) · \(item.style.capitalized) · \(item.wordCount)w"
                            historyRow(
                                id: item.id,
                                title: item.title,
                                targetType: item.targetType,
                                subtitle: subtitle,
                                meta: SrzFormat.relativeDate(item.createdAt),
                                tags: item.tags ?? []
                            )
                        }
                    }
                }
                .padding(.horizontal, 10)
                .padding(.bottom, 12)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func historyRow(
        id: Int64,
        title: String,
        targetType: String,
        subtitle: String,
        meta: String,
        tags: [String]
    ) -> some View {
        let hovered = hoveredHistoryId == id
        return HStack(alignment: .center, spacing: 9) {
            Image(systemName: SrzFormat.targetSymbol(targetType))
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(SrzFormat.targetTint(targetType))
                .frame(width: 26, height: 26)
                .background(SrzFormat.targetTint(targetType).opacity(0.12), in: RoundedRectangle(cornerRadius: 7, style: .continuous))

            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 12.5, weight: .medium))
                    .lineLimit(1)
                Text(subtitle)
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                HStack(spacing: 5) {
                    Text(meta)
                    ForEach(tags.prefix(3), id: \.self) { tag in
                        Text("#\(tag)")
                            .foregroundStyle(Color.accentColor)
                    }
                }
                .font(.system(size: 10))
                .foregroundStyle(.tertiary)
            }

            Spacer(minLength: 4)

            if hovered {
                HStack(spacing: 2) {
                    Button {
                        Task { await state.openHistoryItem(id: id, popOut: true) }
                    } label: {
                        Image(systemName: "arrow.up.left.and.arrow.down.right")
                            .font(.system(size: 10.5))
                    }
                    .buttonStyle(SrzSubtleIconButtonStyle(size: 24))
                    .help("Open in Reader window")

                    Button {
                        state.openHTMLView(id: id)
                    } label: {
                        Image(systemName: "safari")
                            .font(.system(size: 11))
                    }
                    .buttonStyle(SrzSubtleIconButtonStyle(size: 24))
                    .help("Open styled HTML view")
                }
            }
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 6)
        .background(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .fill(hovered ? Color.primary.opacity(0.06) : Color.clear)
        )
        .contentShape(Rectangle())
        .onHover { hoveredHistoryId = $0 ? id : (hoveredHistoryId == id ? nil : hoveredHistoryId) }
        .onTapGesture {
            Task { await state.openHistoryItem(id: id, popOut: false) }
        }
    }
}
