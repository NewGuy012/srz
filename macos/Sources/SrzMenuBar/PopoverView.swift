import AppKit
import SrzAppCore
import SwiftUI
import UniformTypeIdentifiers

struct PopoverView: View {
    @Bindable var state: AppState
    @FocusState private var inputFocused: Bool
    @State private var showAdvanced = false
    @State private var isDropTargeted = false
    @State private var copiedSummary = false

    var body: some View {
        VStack(spacing: 0) {
            topStatusBar
            Divider()

            Picker("", selection: $state.selectedTab) {
                ForEach(PopoverTab.allCases) { tab in
                    Text(tab.rawValue).tag(tab)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(.horizontal, 12)
            .padding(.vertical, 8)

            Divider()

            Group {
                switch state.selectedTab {
                case .summarize:
                    summarizeTab
                case .history:
                    historyTab
                case .settings:
                    settingsTab
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        }
        .frame(width: 430, height: 580)
        .onAppear {
            state.bootstrap()
            inputFocused = true
        }
        .onChange(of: state.inputFocusToken) { _, _ in
            state.selectedTab = .summarize
            inputFocused = true
        }
    }

    // MARK: - Top Bar

    private var topStatusBar: some View {
        HStack(spacing: 8) {
            statusDot
                .frame(width: 8, height: 8)

            modelMenu

            Spacer()

            if case .unreachable = state.serverState, state.llamaAppInstalled {
                Button("Open Llama") { state.openLlamaApp() }
                    .controlSize(.mini)
                    .buttonStyle(.borderedProminent)
            }

            Button {
                Task { await state.refreshBackend() }
            } label: {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 11))
            }
            .buttonStyle(.borderless)
            .help("Refresh LLM backend status")

            Button {
                state.onRequestPopOut?()
            } label: {
                Image(systemName: "uiwindow.split.2x1")
                    .font(.system(size: 11.5))
            }
            .buttonStyle(.borderless)
            .help("Open Pop-Out Reader Window")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(.bar)
    }

    private var statusDot: some View {
        Circle()
            .fill(statusColor)
            .help(statusTooltip)
    }

    private var statusColor: Color {
        switch state.serverState {
        case .checking: .orange
        case .connected: .green
        case .unreachable: .red
        }
    }

    private var statusTooltip: String {
        switch state.serverState {
        case .checking: "Checking \(state.effectiveEndpoint)…"
        case .connected(let models, _): "Connected to \(state.effectiveEndpoint) (\(models.count) model(s))"
        case .unreachable(let msg): "Unreachable: \(msg)"
        }
    }

    @ViewBuilder
    private var modelMenu: some View {
        switch state.serverState {
        case .checking:
            Text("Connecting…")
                .font(.caption.weight(.medium))
                .foregroundStyle(.secondary)
        case .unreachable:
            Text("Backend offline")
                .font(.caption.weight(.medium))
                .foregroundStyle(.red)
                .lineLimit(1)
        case .connected(let models, let active):
            Menu {
                Button {
                    state.modelOverride = ""
                    Task { await state.refreshBackend() }
                } label: {
                    let isSelected = InputClassifier.trimmedNonEmpty(state.modelOverride) == nil
                    Label("Auto-detect", systemImage: isSelected ? "checkmark" : "sparkles")
                }
                if !models.isEmpty {
                    Divider()
                    ForEach(models) { model in
                        Button {
                            state.modelOverride = model.id
                            Task { await state.refreshBackend() }
                        } label: {
                            let loadedTag = model.isLoaded ? " [loaded]" : ""
                            let selected = state.modelOverride == model.id
                            Label("\(model.id)\(loadedTag)", systemImage: selected ? "checkmark" : "cpu")
                        }
                    }
                }
            } label: {
                HStack(spacing: 4) {
                    Text(active ?? "Auto model")
                        .font(.caption.weight(.medium))
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Image(systemName: "chevron.down")
                        .font(.system(size: 8.5, weight: .semibold))
                        .foregroundStyle(.secondary)
                }
            }
            .menuStyle(.borderlessButton)
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    // MARK: - Summarize Tab

    private var summarizeTab: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                modeBar

                ZStack(alignment: .topLeading) {
                    TextEditor(text: $state.inputText)
                        .font(.system(size: 12.5))
                        .focused($inputFocused)
                        .scrollContentBackground(.hidden)
                        .padding(6)
                        .frame(height: 82)
                        .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 8))
                        .overlay(
                            RoundedRectangle(cornerRadius: 8)
                                .stroke(isDropTargeted ? Color.accentColor : Color.primary.opacity(0.1), lineWidth: isDropTargeted ? 2 : 1)
                        )
                        .onDrop(of: [.fileURL, .url, .plainText], isTargeted: $isDropTargeted, perform: handleDrop)

                    if state.inputText.isEmpty {
                        Text("Paste URL, drop a file (PDF, EPUB, DOCX, TXT), or enter text…")
                            .font(.system(size: 12))
                            .foregroundStyle(.tertiary)
                            .padding(.horizontal, 11)
                            .padding(.vertical, 10)
                            .allowsHitTesting(false)
                    }
                }

                quickInputActions

                if state.inputMode == .book {
                    TextField("Optional author (e.g. Frank Herbert)", text: $state.bookAuthor)
                        .textFieldStyle(.roundedBorder)
                        .font(.caption)
                }

                if state.inputMode == .news, let bundles = state.configSnapshot?.feedBundles, !bundles.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(bundles, id: \.self) { bundle in
                                Button("@\(bundle)") {
                                    state.inputText = "@\(bundle)"
                                }
                                .buttonStyle(.bordered)
                                .controlSize(.mini)
                            }
                        }
                    }
                }

                controlsRow

                if showAdvanced {
                    advancedOptionsBox
                }

                actionButtonRow

                if let error = state.activeError {
                    Text(error)
                        .font(.caption)
                        .foregroundStyle(.red)
                        .padding(8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color.red.opacity(0.08), in: RoundedRectangle(cornerRadius: 6))
                }

                if state.isStreaming || state.activeSummary != nil || !state.streamingMarkdown.isEmpty {
                    resultCard
                }
            }
            .padding(12)
        }
    }

    private var modeBar: some View {
        HStack(spacing: 4) {
            ForEach(InputMode.allCases) { mode in
                let selected = state.inputMode == mode
                Button {
                    state.inputMode = mode
                } label: {
                    Text(mode.title)
                        .font(.system(size: 11, weight: selected ? .semibold : .regular))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(
                            selected ? Color.accentColor.opacity(0.16) : Color.clear,
                            in: Capsule()
                        )
                        .foregroundStyle(selected ? Color.accentColor : .secondary)
                }
                .buttonStyle(.plain)
            }
            Spacer()
            if state.inputMode == .auto && !state.inputText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Label(state.detectedInputKind.label, systemImage: state.detectedInputKind.symbolName)
                    .font(.system(size: 10, weight: .medium))
                    .foregroundStyle(.secondary)
            }
        }
    }

    private var quickInputActions: some View {
        HStack(spacing: 8) {
            Button {
                state.summarizeClipboard()
            } label: {
                Label("Clipboard", systemImage: "doc.on.clipboard")
            }
            .controlSize(.small)

            Button {
                state.chooseLocalFile()
            } label: {
                Label("File…", systemImage: "folder")
            }
            .controlSize(.small)

            Spacer()

            if !state.inputText.isEmpty {
                Button("Clear") {
                    state.inputText = ""
                    state.activeError = nil
                }
                .buttonStyle(.borderless)
                .font(.caption)
                .foregroundStyle(.secondary)
            }
        }
    }

    private var controlsRow: some View {
        HStack(spacing: 8) {
            Picker("Style", selection: Binding(
                get: { state.selectedStyleValue },
                set: { state.styleOverride = $0 }
            )) {
                ForEach(state.availableStyles, id: \.self) { style in
                    Text(style.capitalized).tag(style)
                }
            }
            .pickerStyle(.menu)
            .labelsHidden()
            .frame(maxWidth: 140)

            Toggle("Fresh", isOn: $state.noCache)
                .toggleStyle(.checkbox)
                .font(.caption)
                .help("Bypass summary cache (--no-cache)")

            Spacer()

            Button {
                withAnimation(.easeInOut(duration: 0.15)) {
                    showAdvanced.toggle()
                }
            } label: {
                Label("Options", systemImage: showAdvanced ? "chevron.up" : "slider.horizontal.3")
                    .font(.caption)
            }
            .buttonStyle(.borderless)
        }
    }

    private var advancedOptionsBox: some View {
        VStack(spacing: 6) {
            TextField("Focus instruction (optional)", text: $state.focusText)
                .textFieldStyle(.roundedBorder)
                .font(.caption)
            HStack(spacing: 6) {
                TextField("Language (e.g. English)", text: $state.langOverride)
                    .textFieldStyle(.roundedBorder)
                    .font(.caption)
                TextField("Tags (comma-sep)", text: $state.tagsText)
                    .textFieldStyle(.roundedBorder)
                    .font(.caption)
            }
        }
        .padding(8)
        .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 8))
    }

    private var actionButtonRow: some View {
        HStack(spacing: 8) {
            if state.isStreaming {
                Button {
                    state.cancelSummarize()
                } label: {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.mini)
                        Text("Cancel")
                    }
                    .frame(maxWidth: .infinity)
                }
                .controlSize(.regular)
            } else {
                Button {
                    state.summarize()
                } label: {
                    Text("Summarize")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.return, modifiers: .command)
                .disabled(state.inputText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
    }

    private var resultCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center) {
                Text(state.activeSummary?.title ?? "Generating…")
                    .font(.subheadline.weight(.semibold))
                    .lineLimit(1)
                Spacer()
                if let summary = state.activeSummary {
                    if summary.cached {
                        Text("CACHED")
                            .font(.system(size: 9, weight: .bold))
                            .foregroundStyle(.blue)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(Color.blue.opacity(0.12), in: Capsule())
                    }
                    Button {
                        state.copy(summary.summary)
                        copiedSummary = true
                        Task {
                            try? await Task.sleep(for: .seconds(1.2))
                            copiedSummary = false
                        }
                    } label: {
                        Image(systemName: copiedSummary ? "checkmark" : "doc.on.doc")
                    }
                    .buttonStyle(.borderless)
                    .help("Copy summary Markdown")

                    if let id = summary.id {
                        Button {
                            state.openHTMLView(id: id)
                        } label: {
                            Image(systemName: "safari")
                        }
                        .buttonStyle(.borderless)
                        .help("Open styled HTML view")
                    }

                    Button {
                        state.onRequestPopOut?()
                    } label: {
                        Image(systemName: "arrow.up.left.and.arrow.down.right")
                    }
                    .buttonStyle(.borderless)
                    .help("Pop out reader window")
                }
            }

            if !state.streamingThinking.isEmpty && state.streamingMarkdown.isEmpty {
                Label("Thinking…", systemImage: "brain")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            let previewText = state.activeSummary?.summary ?? state.streamingMarkdown
            if !previewText.isEmpty {
                MarkdownView(text: previewText, fontSize: 12.5)
            }

            if let summary = state.activeSummary {
                HStack(spacing: 8) {
                    if summary.wordCount > 0 { Text("\(summary.wordCount) words") }
                    if let tps = summary.tokensPerSecond, tps > 0 {
                        Text(String(format: "%.1f tok/s", tps))
                    }
                    if summary.durationMs > 0 {
                        Text(String(format: "%.1fs", Double(summary.durationMs) / 1000.0))
                    }
                }
                .font(.caption2)
                .foregroundStyle(.secondary)

                Divider()

                if !state.qaMessages.isEmpty || state.isAsking {
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(state.qaMessages.suffix(2)) { msg in
                            HStack(alignment: .top, spacing: 5) {
                                Text(msg.role == .user ? "Q:" : "A:")
                                    .font(.caption.weight(.bold))
                                    .foregroundStyle(msg.role == .user ? Color.accentColor : .secondary)
                                Text(msg.content)
                                    .font(.caption)
                                    .lineLimit(msg.role == .user ? 2 : 6)
                                    .textSelection(.enabled)
                            }
                        }
                        if state.isAsking {
                            Text(state.streamingAnswer.isEmpty ? "Thinking…" : state.streamingAnswer)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(5)
                        }
                    }
                }

                HStack(spacing: 6) {
                    TextField("Ask a follow-up…", text: $state.qaDraft)
                        .textFieldStyle(.roundedBorder)
                        .font(.caption)
                        .onSubmit { state.sendQuestion() }
                        .disabled(state.isAsking)
                    Button("Ask") { state.sendQuestion() }
                        .controlSize(.small)
                        .disabled(state.qaDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || state.isAsking)
                }

                if let qaError = state.qaError {
                    Text(qaError).font(.caption2).foregroundStyle(.red)
                }
            }
        }
        .padding(10)
        .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 10))
        .overlay(
            RoundedRectangle(cornerRadius: 10)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - History Tab

    private var historyTab: some View {
        VStack(spacing: 0) {
            HStack(spacing: 6) {
                TextField("Search saved summaries…", text: $state.searchQuery)
                    .textFieldStyle(.roundedBorder)
                    .font(.caption)
                    .onChange(of: state.searchQuery) { _, _ in
                        state.scheduleSearch()
                    }
                Button {
                    Task { await state.loadHistory() }
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .buttonStyle(.borderless)
                .help("Reload history")
            }
            .padding(10)

            if let err = state.historyError {
                Text(err)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .padding(.horizontal, 10)
            }

            List {
                let query = state.searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
                if !query.isEmpty {
                    if state.searchResults.isEmpty {
                        Text("No matches for \"\(query)\".")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(state.searchResults) { res in
                            historyRow(
                                id: res.id,
                                title: res.title,
                                targetType: res.targetType,
                                subtitle: res.snippet,
                                meta: res.createdAt,
                                tags: res.tags
                            )
                        }
                    }
                } else if state.historyItems.isEmpty {
                    Text(state.isLoadingHistory ? "Loading history…" : "No summaries yet.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(state.historyItems) { item in
                        historyRow(
                            id: item.id,
                            title: item.title,
                            targetType: item.targetType,
                            subtitle: "\(item.style) · \(item.model) · \(item.wordCount) words",
                            meta: item.createdAt,
                            tags: item.tags
                        )
                    }
                }
            }
            .listStyle(.plain)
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
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: targetSymbol(targetType))
                .foregroundStyle(.secondary)
                .frame(width: 16)
                .padding(.top, 2)

            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.caption.weight(.semibold))
                    .lineLimit(1)
                Text(subtitle)
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                HStack(spacing: 5) {
                    Text("#\(id) · \(meta)")
                    ForEach(tags.prefix(3), id: \.self) { tag in
                        Text("#\(tag)")
                            .foregroundStyle(Color.accentColor)
                    }
                }
                .font(.system(size: 10))
                .foregroundStyle(.tertiary)
            }

            Spacer()

            HStack(spacing: 4) {
                Button {
                    Task { await state.openHistoryItem(id: id, popOut: true) }
                } label: {
                    Image(systemName: "uiwindow.split.2x1")
                }
                .buttonStyle(.borderless)
                .help("Open in Reader Window")

                Button {
                    state.openHTMLView(id: id)
                } label: {
                    Image(systemName: "safari")
                }
                .buttonStyle(.borderless)
                .help("Open HTML view")
            }
            .foregroundStyle(.secondary)
        }
        .contentShape(Rectangle())
        .onTapGesture {
            Task { await state.openHistoryItem(id: id, popOut: false) }
        }
        .padding(.vertical, 2)
    }

    // MARK: - Settings Tab

    private var settingsTab: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                GroupBox("LLM Backend Overrides") {
                    VStack(alignment: .leading, spacing: 6) {
                        TextField("Endpoint (default: \(state.configSnapshot?.baseUrl ?? "http://localhost:9931/v1"))", text: $state.endpointOverride)
                            .textFieldStyle(.roundedBorder)
                            .font(.caption)

                        if let profiles = state.configSnapshot?.profiles, !profiles.isEmpty {
                            Picker("Profile", selection: $state.profileOverride) {
                                Text("Default").tag("")
                                ForEach(profiles, id: \.self) { profile in
                                    Text(profile).tag(profile)
                                }
                            }
                            .font(.caption)
                        }

                        Picker("Default Style", selection: $state.styleOverride) {
                            Text("Config default (\(state.configSnapshot?.style ?? "concise"))").tag("")
                            ForEach(state.availableStyles, id: \.self) { style in
                                Text(style.capitalized).tag(style)
                            }
                        }
                        .font(.caption)

                        TextField("Default language (optional)", text: $state.langOverride)
                            .textFieldStyle(.roundedBorder)
                            .font(.caption)

                        HStack {
                            Spacer()
                            Button("Apply & Reconnect") {
                                Task {
                                    await state.loadConfig()
                                    await state.refreshBackend()
                                }
                            }
                            .controlSize(.small)
                        }
                    }
                    .padding(4)
                }

                GroupBox("Shortcut") {
                    HStack {
                        Toggle("Global Hotkey", isOn: $state.hotkeyEnabled)
                            .font(.caption)
                        Spacer()
                        Picker("", selection: $state.hotkeyPreset) {
                            ForEach(HotKeyPreset.allCases) { preset in
                                Text(preset.displayTitle).tag(preset)
                            }
                        }
                        .labelsHidden()
                        .frame(width: 90)
                        .disabled(!state.hotkeyEnabled)
                    }
                    .padding(4)
                }

                GroupBox("srz CLI & Diagnostics") {
                    VStack(alignment: .leading, spacing: 6) {
                        TextField("Custom srz path (optional)", text: $state.customSrzPath)
                            .textFieldStyle(.roundedBorder)
                            .font(.caption)
                            .onSubmit { state.refreshBinaryInfo() }

                        HStack {
                            Text(state.srzVersion ?? "srz not found")
                                .font(.caption2.monospaced())
                                .foregroundStyle(state.srzVersion == nil ? .red : .secondary)
                            Spacer()
                            if let src = state.srzBinarySource {
                                Text(src.rawValue)
                                    .font(.system(size: 10))
                                    .foregroundStyle(.tertiary)
                            }
                        }

                        HStack(spacing: 8) {
                            Button(state.isRunningDoctor ? "Checking…" : "Run Doctor") {
                                state.refreshBinaryInfo()
                                Task { await state.runDoctor() }
                            }
                            .controlSize(.small)
                            .disabled(state.isRunningDoctor)

                            Button(state.configSnapshot?.configExists == true ? "Open config.toml" : "Init Config") {
                                state.openOrInitConfig()
                            }
                            .controlSize(.small)

                            Button("Dashboard") {
                                state.openDashboard()
                            }
                            .controlSize(.small)
                        }

                        if let report = state.doctorReport {
                            VStack(alignment: .leading, spacing: 3) {
                                Text("• LLM: \(report.llm.reachable ? "OK" : "Offline") · \(report.llm.capabilities.map { "\($0.backendKind), n_ctx=\($0.nCtx)" } ?? report.llm.endpoint)")
                                Text("• Hardware: \(report.hardware.device) (\(String(format: "%.0f GB", report.hardware.totalMemoryGb)), rec \(report.hardware.recommendedContextDisplay))")
                                Text("• Database: \(report.database.healthy ? "Healthy" : "Error") (\(report.database.totalSummaries) summaries)")
                            }
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                            .padding(.top, 2)
                        }

                        if let notice = state.statusNotice {
                            Text(notice).font(.caption2).foregroundStyle(.red)
                        }
                    }
                    .padding(4)
                }

                HStack {
                    Spacer()
                    Button("Quit srz") {
                        NSApplication.shared.terminate(nil)
                    }
                    .controlSize(.small)
                }
            }
            .padding(12)
        }
    }

    // MARK: - Helpers

    private func handleDrop(providers: [NSItemProvider]) -> Bool {
        guard let provider = providers.first else { return false }
        if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
            provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier) { item, _ in
                let path: String?
                if let data = item as? Data, let url = URL(dataRepresentation: data, relativeTo: nil) {
                    path = url.path
                } else if let url = item as? URL {
                    path = url.path
                } else {
                    path = nil
                }
                if let path {
                    Task { @MainActor in
                        state.inputText = path
                        state.inputMode = .document
                    }
                }
            }
            return true
        }
        if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier) {
            provider.loadItem(forTypeIdentifier: UTType.url.identifier) { item, _ in
                let urlString: String?
                if let data = item as? Data, let url = URL(dataRepresentation: data, relativeTo: nil) {
                    urlString = url.absoluteString
                } else if let url = item as? URL {
                    urlString = url.absoluteString
                } else {
                    urlString = nil
                }
                if let urlString {
                    Task { @MainActor in
                        state.inputText = urlString
                        state.inputMode = .auto
                    }
                }
            }
            return true
        }
        if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier) {
            _ = provider.loadObject(ofClass: String.self) { str, _ in
                if let str {
                    Task { @MainActor in
                        state.inputText = str
                        state.inputMode = .auto
                    }
                }
            }
            return true
        }
        return false
    }

    private func targetSymbol(_ type: String) -> String {
        switch type {
        case "youtube": "play.rectangle"
        case "web": "globe"
        case "file": "doc.text"
        case "book": "book"
        case "news": "newspaper"
        default: "text.alignleft"
        }
    }
}
