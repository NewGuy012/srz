import AppKit
import Foundation
import Observation
import SrzAppCore

struct QAMessage: Identifiable, Sendable, Equatable {
    enum Role: Sendable, Equatable {
        case user
        case assistant
    }

    let id = UUID()
    let role: Role
    let content: String
    let reasoning: String?
}

enum PopoverRoute: Equatable {
    case home
    case history
    case settings
}

enum ServerState: Equatable {
    case checking
    case connected(models: [ModelInfo], activeModel: String?)
    case unreachable(String)
}

@MainActor
@Observable
final class AppState {
    private enum DefaultsKey {
        static let endpointOverride = "srz.endpointOverride"
        static let modelOverride = "srz.modelOverride"
        static let profileOverride = "srz.profileOverride"
        static let styleOverride = "srz.styleOverride"
        static let langOverride = "srz.langOverride"
        static let customSrzPath = "srz.customSrzPath"
        static let hotkeyEnabled = "srz.hotkeyEnabled"
        static let hotkeyPreset = "srz.hotkeyPreset"
    }

    let runner = SrzRunner()
    var onRequestPopOut: (() -> Void)?
    var onPreferredHeightChange: ((CGFloat) -> Void)?
    var onStatusIconChange: ((Bool) -> Void)?
    var onHotKeyChange: ((Bool, HotKeyPreset) -> Void)?

    // Navigation
    var route: PopoverRoute = .home
    var inputFocusToken = 0

    // Persisted overrides (UserDefaults; never writes config.toml)
    var endpointOverride: String {
        didSet { defaults.set(endpointOverride, forKey: DefaultsKey.endpointOverride) }
    }
    var modelOverride: String {
        didSet { defaults.set(modelOverride, forKey: DefaultsKey.modelOverride) }
    }
    var profileOverride: String {
        didSet { defaults.set(profileOverride, forKey: DefaultsKey.profileOverride) }
    }
    var styleOverride: String {
        didSet { defaults.set(styleOverride, forKey: DefaultsKey.styleOverride) }
    }
    var langOverride: String {
        didSet { defaults.set(langOverride, forKey: DefaultsKey.langOverride) }
    }
    var customSrzPath: String {
        didSet { defaults.set(customSrzPath, forKey: DefaultsKey.customSrzPath) }
    }
    var hotkeyEnabled: Bool {
        didSet {
            defaults.set(hotkeyEnabled, forKey: DefaultsKey.hotkeyEnabled)
            onHotKeyChange?(hotkeyEnabled, hotkeyPreset)
        }
    }
    var hotkeyPreset: HotKeyPreset {
        didSet {
            defaults.set(hotkeyPreset.rawValue, forKey: DefaultsKey.hotkeyPreset)
            onHotKeyChange?(hotkeyEnabled, hotkeyPreset)
        }
    }

    // Backend & Config
    var configSnapshot: ConfigSnapshot?
    var serverState: ServerState = .checking
    var srzVersion: String?
    var srzBinarySource: BinaryLocator.Source?
    var srzBinaryPath: String?
    var doctorReport: DoctorReport?
    var isRunningDoctor = false
    var statusNotice: String?

    // Summarize input & state
    var inputText = ""
    var inputMode: InputMode = .auto
    var bookAuthor = ""
    var focusText = ""
    var tagsText = ""
    var noCache = false
    var isStreaming = false {
        didSet { onStatusIconChange?(isStreaming || isAsking) }
    }
    var streamingMarkdown = ""
    var streamingThinking = ""
    var activeSummary: SummaryOutcome?
    var activeError: String?
    var pendingClarification: InputClassifier.Ambiguity?

    // Follow-up Q&A state
    var chatId: Int64?
    var qaMessages: [QAMessage] = []
    var qaDraft = ""
    var isAsking = false {
        didSet { onStatusIconChange?(isStreaming || isAsking) }
    }
    var streamingAnswer = ""
    var streamingAskThinking = ""
    var qaError: String?

    // History & Search
    var historyItems: [HistoryEntry] = []
    var searchQuery = ""
    var searchResults: [SearchResult] = []
    var isLoadingHistory = false
    var historyError: String?

    private let defaults = UserDefaults.standard
    private var summarizeTask: Task<Void, Never>?
    private var askTask: Task<Void, Never>?
    private var searchTask: Task<Void, Never>?
    private var lastFallbackAskTarget: InputClassifier.AskTarget?
    private var bootstrapped = false

    init() {
        endpointOverride = defaults.string(forKey: DefaultsKey.endpointOverride) ?? ""
        modelOverride = defaults.string(forKey: DefaultsKey.modelOverride) ?? ""
        profileOverride = defaults.string(forKey: DefaultsKey.profileOverride) ?? ""
        styleOverride = defaults.string(forKey: DefaultsKey.styleOverride) ?? ""
        langOverride = defaults.string(forKey: DefaultsKey.langOverride) ?? ""
        customSrzPath = defaults.string(forKey: DefaultsKey.customSrzPath) ?? ""
        if defaults.object(forKey: DefaultsKey.hotkeyEnabled) == nil {
            hotkeyEnabled = true
        } else {
            hotkeyEnabled = defaults.bool(forKey: DefaultsKey.hotkeyEnabled)
        }
        let presetRaw = defaults.string(forKey: DefaultsKey.hotkeyPreset) ?? ""
        hotkeyPreset = HotKeyPreset(rawValue: presetRaw) ?? .optionCommandS
    }

    var llamaAppInstalled: Bool {
        FileManager.default.fileExists(atPath: "/Applications/Llama.app")
    }

    var effectiveEndpoint: String {
        InputClassifier.trimmedNonEmpty(endpointOverride)
            ?? configSnapshot?.baseUrl
            ?? "http://localhost:9931/v1"
    }

    var preferredModelLabel: String {
        switch serverState {
        case .checking:
            "Connecting…"
        case .unreachable:
            "Offline"
        case .connected(let models, let active):
            if let active, let match = models.first(where: { $0.id == active }) {
                match.displayName
            } else if let active {
                ModelInfo.formatDisplayName(active).name
            } else {
                "Auto"
            }
        }
    }

    var availableStyles: [String] {
        var list = ["concise", "bullets", "detailed"]
        for custom in configSnapshot?.customStyles ?? [] {
            if !list.contains(where: { $0.caseInsensitiveCompare(custom) == .orderedSame }) {
                list.append(custom)
            }
        }
        return list
    }

    var selectedStyleValue: String {
        InputClassifier.trimmedNonEmpty(styleOverride)
            ?? configSnapshot?.style
            ?? "concise"
    }

    var customBinaryArg: String? {
        InputClassifier.trimmedNonEmpty(customSrzPath)
    }

    var detectedInputKind: InputClassifier.DetectedKind {
        InputClassifier.classify(rawInput: inputText, mode: inputMode)
    }

    var hasActiveOptions: Bool {
        InputClassifier.trimmedNonEmpty(focusText) != nil
            || InputClassifier.trimmedNonEmpty(langOverride) != nil
            || InputClassifier.trimmedNonEmpty(tagsText) != nil
            || noCache
    }

    var hasAnyActiveContent: Bool {
        isStreaming || activeSummary != nil || !streamingMarkdown.isEmpty || activeError != nil
    }

    var inputPlaceholder: String {
        switch inputMode {
        case .auto: "Paste URL, text, or drop a file…"
        case .web: "Paste a webpage or YouTube URL…"
        case .document: "Drop or choose a file path…"
        case .book: "Enter a book title…"
        case .news: "Enter a topic or pick @bundle…"
        case .stdin: "Paste or type text to summarize…"
        }
    }

    var summarizeOptions: SummarizeOptions {
        SummarizeOptions(
            baseURL: InputClassifier.trimmedNonEmpty(endpointOverride),
            model: InputClassifier.trimmedNonEmpty(modelOverride),
            profile: InputClassifier.trimmedNonEmpty(profileOverride),
            style: InputClassifier.trimmedNonEmpty(styleOverride),
            lang: InputClassifier.trimmedNonEmpty(langOverride),
            focus: InputClassifier.trimmedNonEmpty(focusText),
            tags: tagsText,
            noCache: noCache,
            author: inputMode == .book ? InputClassifier.trimmedNonEmpty(bookAuthor) : nil
        )
    }

    func bootstrap() {
        guard !bootstrapped else { return }
        bootstrapped = true
        Task {
            await reloadEnvironment()
        }
    }

    func reloadEnvironment() async {
        refreshBinaryInfo()
        async let cfg: Void = loadConfig()
        async let backend: Void = refreshBackend()
        async let history: Void = loadHistory()
        _ = await (cfg, backend, history)
    }

    func refreshBinaryInfo() {
        if let resolved = BinaryLocator.resolve(customPath: customBinaryArg) {
            srzBinarySource = resolved.source
            srzBinaryPath = resolved.url.path
            Task {
                srzVersion = try? await runner.version(customBinaryPath: customBinaryArg)
            }
        } else {
            srzBinarySource = nil
            srzBinaryPath = nil
            srzVersion = nil
        }
    }

    func loadConfig() async {
        var args = ["--json"]
        if let profile = InputClassifier.trimmedNonEmpty(profileOverride) {
            args.append(contentsOf: ["--profile", profile])
        }
        args.append(contentsOf: ["config", "show"])
        do {
            configSnapshot = try await runner.runJSON(
                ConfigSnapshot.self,
                args: args,
                customBinaryPath: customBinaryArg
            )
        } catch {
            // Keep existing snapshot; backend/doctor surfaces binary issues cleanly.
        }
    }

    func refreshBackend() async {
        serverState = .checking
        var args = ["--json"]
        if let endpoint = InputClassifier.trimmedNonEmpty(endpointOverride) {
            args.append(contentsOf: ["--base-url", endpoint])
        }
        if let profile = InputClassifier.trimmedNonEmpty(profileOverride) {
            args.append(contentsOf: ["--profile", profile])
        }
        args.append("models")
        do {
            let models = try await runner.runJSON(
                [ModelInfo].self,
                args: args,
                customBinaryPath: customBinaryArg
            )
            let override = InputClassifier.trimmedNonEmpty(modelOverride)
            let loaded = models.first(where: \.isLoaded)?.id
            let active = override ?? loaded ?? configSnapshot?.model ?? (models.count == 1 ? models[0].id : nil)
            serverState = .connected(models: models, activeModel: active)
        } catch {
            serverState = .unreachable(error.localizedDescription)
        }
    }

    func openLlamaApp() {
        let url = URL(fileURLWithPath: "/Applications/Llama.app")
        let config = NSWorkspace.OpenConfiguration()
        NSWorkspace.shared.openApplication(at: url, configuration: config) { [weak self] _, _ in
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(1.5))
                await self?.refreshBackend()
            }
        }
    }

    func summarizeClipboard() {
        guard let text = NSPasteboard.general.string(forType: .string)?
            .trimmingCharacters(in: .whitespacesAndNewlines),
            !text.isEmpty
        else {
            activeError = "Clipboard is empty or does not contain text."
            return
        }
        inputText = text
        inputMode = .auto
        route = .home
        summarize()
    }

    func resolveClarification(as mode: InputMode, rewrittenInput: String? = nil) {
        pendingClarification = nil
        if let rewrittenInput {
            inputText = rewrittenInput
        }
        inputMode = mode
        summarize(forceNoCache: false, bypassClarification: true)
    }

    func summarize(forceNoCache: Bool = false, bypassClarification: Bool = false) {
        let raw = inputText
        guard !raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            activeError = "Paste a URL, file path, book title, news topic, or text to summarize."
            return
        }

        if !bypassClarification, let ambiguity = InputClassifier.detectAmbiguity(rawInput: raw, mode: inputMode) {
            pendingClarification = ambiguity
            activeError = nil
            return
        }
        pendingClarification = nil

        cancelSummarize()
        cancelAsk()
        resetQA()

        var opts = summarizeOptions
        if forceNoCache { opts.noCache = true }
        let invocation = InputClassifier.buildSummarizeArgs(
            rawInput: raw,
            mode: inputMode,
            options: opts,
            stream: true
        )
        switch invocation.detected {
        case .web, .youtube, .remotePDF:
            lastFallbackAskTarget = .web(raw.trimmingCharacters(in: .whitespacesAndNewlines))
        case .document:
            lastFallbackAskTarget = .document(raw.trimmingCharacters(in: .whitespacesAndNewlines))
        case .book:
            lastFallbackAskTarget = .book(
                title: raw.trimmingCharacters(in: .whitespacesAndNewlines),
                author: opts.author
            )
        case .news, .stdin:
            lastFallbackAskTarget = .latest
        }

        isStreaming = true
        streamingMarkdown = ""
        streamingThinking = ""
        activeError = nil
        activeSummary = nil

        let customBin = customBinaryArg
        summarizeTask = Task {
            do {
                let stream = runner.streamEvents(
                    args: invocation.args,
                    stdin: invocation.stdinData,
                    resultType: SummaryOutcome.self,
                    customBinaryPath: customBin
                )
                for try await event in stream {
                    switch event {
                    case .thinking(let chunk):
                        streamingThinking.append(chunk)
                    case .delta(let chunk):
                        streamingMarkdown.append(chunk)
                    case .result(let outcome):
                        activeSummary = outcome
                        streamingMarkdown = outcome.summary
                        if let reasoning = outcome.reasoning, !reasoning.isEmpty {
                            streamingThinking = reasoning
                        }
                    }
                }
                isStreaming = false
                if activeSummary != nil {
                    await loadHistory()
                }
            } catch is CancellationError {
                isStreaming = false
            } catch {
                isStreaming = false
                activeError = error.localizedDescription
            }
        }
    }

    func resummarizeCurrent() {
        guard let summary = activeSummary else {
            summarize(forceNoCache: true)
            return
        }
        if let url = summary.url, !url.isEmpty {
            inputText = url
            switch summary.targetType {
            case "file": inputMode = .document
            case "book": inputMode = .book
            case "news": inputMode = .news
            default: inputMode = .web
            }
        }
        summarize(forceNoCache: true)
    }

    func clearActiveSummary() {
        cancelSummarize()
        resetQA()
        activeSummary = nil
        streamingMarkdown = ""
        streamingThinking = ""
        activeError = nil
        pendingClarification = nil
    }

    func cancelSummarize() {
        summarizeTask?.cancel()
        summarizeTask = nil
        isStreaming = false
    }

    func cancelAsk() {
        askTask?.cancel()
        askTask = nil
        isAsking = false
    }

    func resetQA() {
        cancelAsk()
        chatId = nil
        qaMessages = []
        streamingAnswer = ""
        streamingAskThinking = ""
        qaError = nil
    }

    func sendQuestion() {
        let question = qaDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !question.isEmpty, !isAsking else { return }

        let target: InputClassifier.AskTarget
        if let chatId {
            target = .resume(chatId)
        } else if let summaryID = activeSummary?.id {
            target = .libraryID(summaryID)
        } else if let url = activeSummary?.url, !url.isEmpty {
            if InputClassifier.isHTTPURL(url) {
                target = .web(url)
            } else if activeSummary?.targetType == "file" {
                target = .document(url)
            } else {
                target = lastFallbackAskTarget ?? .latest
            }
        } else {
            target = lastFallbackAskTarget ?? .latest
        }

        qaMessages.append(QAMessage(role: .user, content: question, reasoning: nil))
        qaDraft = ""
        qaError = nil
        streamingAnswer = ""
        streamingAskThinking = ""
        isAsking = true

        let args = InputClassifier.buildAskArgs(
            question: question,
            target: target,
            options: summarizeOptions,
            stream: true
        )
        let customBin = customBinaryArg
        askTask = Task {
            do {
                var finalAnswer: String?
                var finalReasoning: String?
                let stream = runner.streamEvents(
                    args: args,
                    stdin: nil,
                    resultType: AskOutcome.self,
                    customBinaryPath: customBin
                )
                for try await event in stream {
                    switch event {
                    case .thinking(let chunk):
                        streamingAskThinking.append(chunk)
                    case .delta(let chunk):
                        streamingAnswer.append(chunk)
                    case .result(let outcome):
                        if let cid = outcome.chatId { chatId = cid }
                        finalAnswer = outcome.answer
                        finalReasoning = outcome.reasoning
                    }
                }
                let answerText = finalAnswer ?? streamingAnswer
                if !answerText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    qaMessages.append(QAMessage(
                        role: .assistant,
                        content: answerText,
                        reasoning: finalReasoning ?? (streamingAskThinking.isEmpty ? nil : streamingAskThinking)
                    ))
                }
                streamingAnswer = ""
                streamingAskThinking = ""
                isAsking = false
            } catch is CancellationError {
                if !streamingAnswer.isEmpty {
                    qaMessages.append(QAMessage(role: .assistant, content: streamingAnswer, reasoning: nil))
                }
                streamingAnswer = ""
                streamingAskThinking = ""
                isAsking = false
            } catch {
                streamingAnswer = ""
                streamingAskThinking = ""
                isAsking = false
                qaError = error.localizedDescription
            }
        }
    }

    func loadHistory() async {
        isLoadingHistory = true
        historyError = nil
        do {
            historyItems = try await runner.runJSON(
                [HistoryEntry].self,
                args: ["--json", "history", "--limit", "50"],
                customBinaryPath: customBinaryArg
            )
        } catch {
            historyError = error.localizedDescription
        }
        isLoadingHistory = false
    }

    func scheduleSearch() {
        searchTask?.cancel()
        let query = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty else {
            searchResults = []
            return
        }
        searchTask = Task {
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled else { return }
            do {
                searchResults = try await runner.runJSON(
                    [SearchResult].self,
                    args: ["--json", "find", "--", query],
                    customBinaryPath: customBinaryArg
                )
            } catch {
                historyError = error.localizedDescription
            }
        }
    }

    func openHistoryItem(id: Int64, popOut: Bool = false) async {
        activeError = nil
        do {
            let item = try await runner.runJSON(
                SummaryOutcome.self,
                args: ["--json", "show", String(id)],
                customBinaryPath: customBinaryArg
            )
            cancelSummarize()
            resetQA()
            activeSummary = item
            streamingMarkdown = item.summary
            streamingThinking = item.reasoning ?? ""
            if popOut {
                onRequestPopOut?()
            } else {
                route = .home
            }
        } catch {
            historyError = error.localizedDescription
        }
    }

    func openHTMLView(id: Int64) {
        let customBin = customBinaryArg
        Task {
            do {
                try await runner.runVoid(
                    args: ["show", String(id), "--open", "--quiet", "--paging", "never"],
                    customBinaryPath: customBin
                )
            } catch {
                statusNotice = error.localizedDescription
            }
        }
    }

    func openDashboard() {
        let customBin = customBinaryArg
        Task {
            do {
                try await runner.runVoid(
                    args: ["index", "--open", "--quiet"],
                    customBinaryPath: customBin
                )
            } catch {
                statusNotice = error.localizedDescription
            }
        }
    }

    func openOrInitConfig() {
        let customBin = customBinaryArg
        Task {
            if configSnapshot == nil { await loadConfig() }
            let path = configSnapshot?.configPath
                ?? "\(NSHomeDirectory())/.config/srz/config.toml"
            if !FileManager.default.fileExists(atPath: path) {
                try? await runner.runVoid(args: ["config", "init", "--quiet"], customBinaryPath: customBin)
                await loadConfig()
            }
            NSWorkspace.shared.open(URL(fileURLWithPath: path))
        }
    }

    func runDoctor() async {
        isRunningDoctor = true
        statusNotice = nil
        var args = ["--json"]
        if let endpoint = InputClassifier.trimmedNonEmpty(endpointOverride) {
            args.append(contentsOf: ["--base-url", endpoint])
        }
        if let profile = InputClassifier.trimmedNonEmpty(profileOverride) {
            args.append(contentsOf: ["--profile", profile])
        }
        if let model = InputClassifier.trimmedNonEmpty(modelOverride) {
            args.append(contentsOf: ["--model", model])
        }
        args.append("doctor")
        do {
            doctorReport = try await runner.runJSON(
                DoctorReport.self,
                args: args,
                customBinaryPath: customBinaryArg
            )
        } catch {
            statusNotice = error.localizedDescription
        }
        isRunningDoctor = false
    }

    func chooseLocalFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            inputText = url.path
            inputMode = .document
        }
    }

    func chooseCustomBinary() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            customSrzPath = url.path
            refreshBinaryInfo()
        }
    }

    func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    func shutdown() {
        summarizeTask?.cancel()
        askTask?.cancel()
        searchTask?.cancel()
        runner.terminateAll()
    }
}
