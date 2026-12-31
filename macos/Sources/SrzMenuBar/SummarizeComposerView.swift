import AppKit
import SrzAppCore
import SwiftUI
import UniformTypeIdentifiers

struct SummarizeComposerView: View {
    @Bindable var state: AppState
    var focusTrigger: Int = 0
    var autoFocus: Bool = false

    @FocusState private var inputFocused: Bool
    @State private var showOptions = false
    @State private var isDropTargeted = false

    var body: some View {
        let canSubmit = !state.inputText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        VStack(spacing: 0) {
            ZStack(alignment: .topTrailing) {
                TextField(state.inputPlaceholder, text: $state.inputText, axis: .vertical)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13))
                    .lineLimit(2...5)
                    .focused($inputFocused)
                    .padding(.leading, 12)
                    .padding(.trailing, state.inputText.isEmpty ? 12 : 28)
                    .padding(.top, 11)
                    .padding(.bottom, 8)

                if !state.inputText.isEmpty {
                    Button {
                        state.inputText = ""
                        state.activeError = nil
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 12))
                            .foregroundStyle(.tertiary)
                    }
                    .buttonStyle(.plain)
                    .padding(.top, 10)
                    .padding(.trailing, 9)
                    .help("Clear input")
                }
            }

            if state.inputMode == .book {
                Divider().opacity(0.45).padding(.horizontal, 12)
                TextField("Author (optional, e.g. Frank Herbert)", text: $state.bookAuthor)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
            }

            if state.inputMode == .news, let bundles = state.configSnapshot?.feedBundles, !bundles.isEmpty {
                Divider().opacity(0.45).padding(.horizontal, 12)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 5) {
                        ForEach(bundles, id: \.self) { bundle in
                            Button("@\(bundle)") { state.inputText = "@\(bundle)" }
                                .buttonStyle(.plain)
                                .font(.system(size: 11, weight: .medium))
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(Color.primary.opacity(0.06), in: Capsule())
                        }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                }
            }

            if let ambiguity = state.pendingClarification {
                Divider().opacity(0.45).padding(.horizontal, 12)
                clarificationBar(ambiguity)
            }

            Divider().opacity(0.35).padding(.horizontal, 10)

            HStack(spacing: 3) {
                modeMenu

                Button {
                    state.summarizeClipboard()
                } label: {
                    Image(systemName: "doc.on.clipboard")
                        .font(.system(size: 11.5))
                }
                .buttonStyle(SrzSubtleIconButtonStyle(size: 24))
                .help("Summarize clipboard")

                Button {
                    state.chooseLocalFile()
                } label: {
                    Image(systemName: "paperclip")
                        .font(.system(size: 11.5))
                }
                .buttonStyle(SrzSubtleIconButtonStyle(size: 24))
                .help("Attach local file")

                styleMenu

                Button {
                    showOptions.toggle()
                } label: {
                    ZStack(alignment: .topTrailing) {
                        Image(systemName: "slider.horizontal.3")
                            .font(.system(size: 11.5))
                        if state.hasActiveOptions {
                            Circle()
                                .fill(Color.accentColor)
                                .frame(width: 5, height: 5)
                                .offset(x: 2, y: -2)
                        }
                    }
                }
                .buttonStyle(SrzSubtleIconButtonStyle(size: 24))
                .help("Options (focus, language, tags, cache)")
                .popover(isPresented: $showOptions, arrowEdge: .bottom) {
                    optionsPopover
                }

                Spacer(minLength: 4)

                if state.isStreaming {
                    Button {
                        state.cancelSummarize()
                    } label: {
                        Image(systemName: "stop.fill")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(.primary)
                            .frame(width: 28, height: 28)
                            .background(Color.primary.opacity(0.14), in: Circle())
                    }
                    .buttonStyle(.plain)
                    .help("Stop generating")
                } else {
                    Button {
                        state.summarize()
                    } label: {
                        Image(systemName: "arrow.up")
                            .font(.system(size: 12.5, weight: .bold))
                            .foregroundStyle(canSubmit ? .white : .secondary)
                            .frame(width: 28, height: 28)
                            .background(canSubmit ? Color.accentColor : Color.primary.opacity(0.10), in: Circle())
                    }
                    .buttonStyle(.plain)
                    .keyboardShortcut(.return, modifiers: .command)
                    .disabled(!canSubmit)
                    .help("Summarize (⌘↩)")
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
        }
        .srzGlassSurface(cornerRadius: 14)
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(isDropTargeted ? Color.accentColor : Color.clear, lineWidth: 1.5)
        )
        .onDrop(of: [.fileURL, .url, .plainText], isTargeted: $isDropTargeted, perform: handleDrop)
        .onAppear {
            if autoFocus { inputFocused = true }
        }
        .onChange(of: focusTrigger) { _, _ in
            inputFocused = true
        }
        .onChange(of: state.inputText) { _, newValue in
            if let current = state.pendingClarification,
               InputClassifier.detectAmbiguity(rawInput: newValue, mode: state.inputMode) != current
            {
                state.pendingClarification = nil
            }
        }
        .onChange(of: state.inputMode) { _, newMode in
            if newMode != .auto {
                state.pendingClarification = nil
            }
        }
    }

    private func clarificationBar(_ ambiguity: InputClassifier.Ambiguity) -> some View {
        HStack(spacing: 6) {
            switch ambiguity {
            case .bareDomain(let suggestedURL):
                Label("Open as URL?", systemImage: "globe")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.secondary)
                Spacer(minLength: 4)
                clarificationPill("Web", prominent: true) {
                    state.resolveClarification(as: .web, rewrittenInput: suggestedURL)
                }
                clarificationPill("Text") {
                    state.resolveClarification(as: .stdin)
                }
            case .missingFile:
                Label("File not found", systemImage: "exclamationmark.triangle.fill")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.orange)
                Spacer(minLength: 4)
                clarificationPill("Send as Text") {
                    state.resolveClarification(as: .stdin)
                }
            case .shortPhrase:
                Text("Summarize as:")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.secondary)
                Spacer(minLength: 4)
                clarificationPill("News") {
                    state.resolveClarification(as: .news)
                }
                clarificationPill("Book") {
                    state.resolveClarification(as: .book)
                }
                clarificationPill("Text") {
                    state.resolveClarification(as: .stdin)
                }
            }

            Button {
                state.pendingClarification = nil
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(.tertiary)
            }
            .buttonStyle(.plain)
            .help("Dismiss")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 7)
    }

    private func clarificationPill(_ title: String, prominent: Bool = false, action: @escaping () -> Void) -> some View {
        Button(title, action: action)
            .buttonStyle(.plain)
            .font(.system(size: 11, weight: .semibold))
            .foregroundStyle(prominent ? Color.white : Color.primary)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(
                prominent ? Color.accentColor : Color.primary.opacity(0.08),
                in: Capsule()
            )
    }

    private var modeMenu: some View {
        let icon: String = {
            if state.inputMode == .auto && !state.inputText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                return state.detectedInputKind.symbolName
            }
            return state.inputMode.symbolName
        }()
        return Menu {
            ForEach(InputMode.allCases) { mode in
                Button {
                    state.inputMode = mode
                } label: {
                    Label(mode.title, systemImage: state.inputMode == mode ? "checkmark" : mode.symbolName)
                }
            }
        } label: {
            HStack(spacing: 3.5) {
                Image(systemName: icon)
                    .font(.system(size: 10.5))
                Text(state.inputMode.title)
                    .font(.system(size: 11.5, weight: .medium))
                Image(systemName: "chevron.down")
                    .font(.system(size: 7.5, weight: .semibold))
                    .foregroundStyle(.tertiary)
            }
            .foregroundStyle(.secondary)
            .padding(.horizontal, 6)
            .padding(.vertical, 4)
            .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .help(state.inputMode == .auto ? "Auto-detect mode (\(state.detectedInputKind.label))" : "Input mode: \(state.inputMode.title)")
    }

    private var styleMenu: some View {
        Menu {
            ForEach(state.availableStyles, id: \.self) { style in
                Button {
                    state.styleOverride = style
                } label: {
                    let selected = state.selectedStyleValue.caseInsensitiveCompare(style) == .orderedSame
                    Label(style.capitalized, systemImage: selected ? "checkmark" : "text.alignleft")
                }
            }
        } label: {
            HStack(spacing: 3) {
                Text(state.selectedStyleValue.capitalized)
                    .font(.system(size: 11.5, weight: .medium))
                Image(systemName: "chevron.down")
                    .font(.system(size: 7.5, weight: .semibold))
                    .foregroundStyle(.tertiary)
            }
            .foregroundStyle(.secondary)
            .padding(.horizontal, 6)
            .padding(.vertical, 4)
            .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .help("Summary style")
    }

    private var optionsPopover: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Summary Options")
                .font(.system(size: 12, weight: .semibold))

            VStack(alignment: .leading, spacing: 4) {
                Text("Focus").font(.caption2).foregroundStyle(.secondary)
                TextField("e.g. key benchmarks & caveats", text: $state.focusText)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12))
            }

            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Language").font(.caption2).foregroundStyle(.secondary)
                    TextField("English", text: $state.langOverride)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 12))
                }
                VStack(alignment: .leading, spacing: 4) {
                    Text("Tags").font(.caption2).foregroundStyle(.secondary)
                    TextField("rust, swift", text: $state.tagsText)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 12))
                }
            }

            Divider()

            Toggle(isOn: $state.noCache) {
                Text("Bypass cache (fresh)")
                    .font(.system(size: 12))
            }
            .toggleStyle(.switch)
            .controlSize(.small)
        }
        .padding(14)
        .frame(width: 260)
    }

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
}
