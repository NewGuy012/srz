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

    private enum TaskSlot: Hashable {
        case summarize, ask, search, version, backend, history, openItem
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
    var qaError: String?

    // History & Search
    var historyItems: [HistoryEntry] = []
    var searchQuery = ""
    var searchResults: [SearchResult] = []
    var isLoadingHistory = false
    var historyError: String?

    private let defaults = UserDefaults.standard
    private var tasks: [TaskSlot: Task<Void, Never>] = [:]
    private var lastFallbackAskTarget: InputClassifier.AskTarget?
    private var bootstrapped = false

    init() {
        endpointOverride = defaults.string(forKey: DefaultsKey.endpointOverride) ?? ""
        modelOverride = defaults.string(forKey: DefaultsKey.modelOverride) ?? ""
        profileOverride = defaults.string(forKey: DefaultsKey.profileOverride) ?? ""
        styleOverride = defaults.string(forKey: DefaultsKey.styleOverride) ?? ""
        langOverride = defaults.string(forKey: DefaultsKey.langOverride) ?? ""
        customSrzPath = defaults.string(forKey: DefaultsKey.customSrzPath) ?? ""
        hotkeyEnabled = defaults.object(forKey: DefaultsKey.hotkeyEnabled) == nil
            ? true
            : defaults.bool(forKey: DefaultsKey.hotkeyEnabled)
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
        case .checking: "Connecting…"
        case .unreachable: "Offline"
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
        isStreaming || activeSummary != nil || !streamingMarkdown.isEmpty
    }

    var canResummarize: Bool {
        resummarizeTarget != nil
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

    private var resummarizeTarget: (input: String, mode: InputMode, author: String?)? {
        if let summary = activeSummary {
            if let url = InputClassifier.trimmedNonEmpty(summary.url) {
                let mode: InputMode = switch summary.targetType {
                case "file": .document
                case "book": .book
                case "news": .news
                default: .web
                }
                return (url, mode, nil)
            }
            if summary.targetType == "book" {
                return (summary.title, .book, summary.author)
            }
            if summary.targetType == "news", summary.title.hasPrefix("News: ") {
                let topic = summary.title.dropFirst(6).trimmingCharacters(in: .whitespacesAndNewlines)
                if !topic.isEmpty { return (topic, .news, nil) }
            }
            if summary.targetType == "stdin", let text = InputClassifier.trimmedNonEmpty(inputText) {
                return (text, .stdin, nil)
            }
            return nil
        }
        guard let text = InputClassifier.trimmedNonEmpty(inputText) else { return nil }
        return (text, inputMode, inputMode == .book ? InputClassifier.trimmedNonEmpty(bookAuthor) : nil)
    }

    @discardableResult
    private func replaceTask(_ slot: TaskSlot, operation: @escaping @MainActor () async -> Void) -> Task<Void, Never> {
        tasks[slot]?.cancel()
        let task = Task { await operation() }
        tasks[slot] = task
        return task
    }

    private func runJSON<T: Decodable & Sendable>(_ type: T.Type, args: [String]) async throws -> T {
        try await runner.runJSON(type, args: args, customBinaryPath: customBinaryArg)
    }

    private func runBackgroundVoid(_ args: [String]) {
        let customBin = customBinaryArg
        Task {
            do {
                try await runner.runVoid(args: args, customBinaryPath: customBin)
            } catch {
                statusNotice = error.localizedDescription
            }
        }
    }

    func bootstrap() {
        guard !bootstrapped else { return }
        bootstrapped = true
        Task { await reloadEnvironment() }
    }

    func reloadEnvironment() async {
        refreshBinaryInfo()
        async let history: Void = loadHistory()
        // Load config before backend so configured model is available when resolving activeModel.
        await loadConfig()
        await refreshBackend()
        await history
    }

    func refreshBinaryInfo() {
        tasks.removeValue(forKey: .version)?.cancel()
        let customBin = customBinaryArg
        guard let resolved = BinaryLocator.resolve(customPath: customBin) else {
            srzBinarySource = nil
            srzVersion = nil
            return
        }
        srzBinarySource = resolved.source
        replaceTask(.version) { [self] in
            let version = try? await runner.version(customBinaryPath: customBin)
            guard !Task.isCancelled else { return }
            srzVersion = version
        }
    }

    func loadConfig() async {
        var args = ["--json"]
        InputClassifier.appendGlobalFlags(
            to: &args,
            options: SummarizeOptions(profile: InputClassifier.trimmedNonEmpty(profileOverride))
        )
        args.append(contentsOf: ["config", "show"])
        if let snapshot = try? await runJSON(ConfigSnapshot.self, args: args) {
            configSnapshot = snapshot
        }
    }

    func refreshBackend() async {
        serverState = .checking
        var args = ["--json"]
        InputClassifier.appendGlobalFlags(
            to: &args,
            options: SummarizeOptions(
                baseURL: InputClassifier.trimmedNonEmpty(endpointOverride),
                profile: InputClassifier.trimmedNonEmpty(profileOverride)
            )
        )
        args.append("models")

        await replaceTask(.backend) { [self] in
            do {
                let models = try await runJSON([ModelInfo].self, args: args)
                guard !Task.isCancelled else { return }
                serverState = .connected(models: models, activeModel: resolveActiveModel(from: models))
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                serverState = .unreachable(error.localizedDescription)
            }
        }.value
    }

    func selectModel(_ modelID: String) {
        modelOverride = modelID
        if case .connected(let models, _) = serverState {
            serverState = .connected(models: models, activeModel: resolveActiveModel(from: models))
        }
    }

    private func resolveActiveModel(from models: [ModelInfo]) -> String? {
        let override = InputClassifier.trimmedNonEmpty(modelOverride)
        let loaded = models.first(where: \.isLoaded)?.id
        return override ?? loaded ?? configSnapshot?.model ?? (models.count == 1 ? models[0].id : nil)
    }

    func openLlamaApp() {
        let url = URL(fileURLWithPath: "/Applications/Llama.app")
        NSWorkspace.shared.openApplication(at: url, configuration: .init()) { [weak self] _, _ in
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
        if let rewrittenInput { inputText = rewrittenInput }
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

        tasks.removeValue(forKey: .openItem)?.cancel()
        cancelSummarize()
        resetQA()

        var opts = summarizeOptions
        if forceNoCache { opts.noCache = true }
        let invocation = InputClassifier.buildSummarizeArgs(rawInput: raw, mode: inputMode, options: opts, stream: true)
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        switch invocation.detected {
        case .web, .youtube, .remotePDF: lastFallbackAskTarget = .web(trimmed)
        case .document: lastFallbackAskTarget = .document(trimmed)
        case .book: lastFallbackAskTarget = .book(title: trimmed, author: opts.author)
        case .news, .stdin: lastFallbackAskTarget = .latest
        }

        isStreaming = true
        streamingMarkdown = ""
        streamingThinking = ""
        activeError = nil
        activeSummary = nil

        let customBin = customBinaryArg
        replaceTask(.summarize) { [self] in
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
        guard let target = resummarizeTarget else { return }
        inputText = target.input
        inputMode = target.mode
        if let author = target.author { bookAuthor = author }
        summarize(forceNoCache: true, bypassClarification: true)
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
        tasks.removeValue(forKey: .summarize)?.cancel()
        isStreaming = false
    }

    func cancelAsk() {
        tasks.removeValue(forKey: .ask)?.cancel()
        isAsking = false
    }

    func resetQA() {
        cancelAsk()
        chatId = nil
        qaMessages = []
        streamingAnswer = ""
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

        qaMessages.append(QAMessage(role: .user, content: question))
        qaDraft = ""
        qaError = nil
        streamingAnswer = ""
        isAsking = true

        let args = InputClassifier.buildAskArgs(question: question, target: target, options: summarizeOptions, stream: true)
        let customBin = customBinaryArg
        replaceTask(.ask) { [self] in
            do {
                var finalAnswer: String?
                let stream = runner.streamEvents(
                    args: args,
                    stdin: nil,
                    resultType: AskOutcome.self,
                    customBinaryPath: customBin
                )
                for try await event in stream {
                    switch event {
                    case .thinking:
                        break
                    case .delta(let chunk):
                        streamingAnswer.append(chunk)
                    case .result(let outcome):
                        if let cid = outcome.chatId { chatId = cid }
                        finalAnswer = outcome.answer
                    }
                }
                let answerText = finalAnswer ?? streamingAnswer
                if !answerText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    qaMessages.append(QAMessage(role: .assistant, content: answerText))
                }
                streamingAnswer = ""
                isAsking = false
            } catch is CancellationError {
                if !streamingAnswer.isEmpty {
                    qaMessages.append(QAMessage(role: .assistant, content: streamingAnswer))
                }
                streamingAnswer = ""
                isAsking = false
            } catch {
                streamingAnswer = ""
                isAsking = false
                qaError = error.localizedDescription
            }
        }
    }

    func loadHistory() async {
        isLoadingHistory = true
        historyError = nil
        await replaceTask(.history) { [self] in
            do {
                let items = try await runJSON([HistoryEntry].self, args: ["--json", "history", "--limit=50"])
                guard !Task.isCancelled else { return }
                historyItems = items
                isLoadingHistory = false
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                historyError = error.localizedDescription
                isLoadingHistory = false
            }
        }.value
    }

    func scheduleSearch() {
        tasks.removeValue(forKey: .search)?.cancel()
        let query = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty else {
            searchResults = []
            historyError = nil
            return
        }
        replaceTask(.search) { [self] in
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled else { return }
            do {
                let results = try await runJSON([SearchResult].self, args: ["--json", "find", "--", query])
                guard !Task.isCancelled else { return }
                searchResults = results
                historyError = nil
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                historyError = error.localizedDescription
            }
        }
    }

    func openHistoryItem(id: Int64, popOut: Bool = false) async {
        guard id > 0 else { return }
        activeError = nil
        await replaceTask(.openItem) { [self] in
            do {
                let item = try await runJSON(SummaryOutcome.self, args: ["--json", "show", "--", String(id)])
                guard !Task.isCancelled else { return }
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
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                historyError = error.localizedDescription
            }
        }.value
    }

    func openHTMLView(id: Int64) {
        guard id > 0 else { return }
        runBackgroundVoid(["show", "--open", "--quiet", "--paging=never", "--", String(id)])
    }

    func openDashboard() {
        runBackgroundVoid(["index", "--open", "--quiet"])
    }

    func openOrInitConfig() {
        let customBin = customBinaryArg
        Task {
            statusNotice = nil
            if configSnapshot == nil { await loadConfig() }
            let path = configSnapshot?.configPath
                ?? "\(NSHomeDirectory())/.config/srz/config.toml"
            if !FileManager.default.fileExists(atPath: path) {
                do {
                    try await runner.runVoid(args: ["config", "init", "--quiet"], customBinaryPath: customBin)
                    await loadConfig()
                } catch {
                    statusNotice = error.localizedDescription
                    return
                }
            }
            guard InputClassifier.isRegularFile(at: path),
                  !FileManager.default.isExecutableFile(atPath: path)
            else {
                statusNotice = "Refused to open non-config file at \(path)."
                return
            }
            NSWorkspace.shared.open(URL(fileURLWithPath: path))
        }
    }

    func runDoctor() async {
        isRunningDoctor = true
        statusNotice = nil
        var args = ["--json"]
        InputClassifier.appendGlobalFlags(
            to: &args,
            options: SummarizeOptions(
                baseURL: InputClassifier.trimmedNonEmpty(endpointOverride),
                model: InputClassifier.trimmedNonEmpty(modelOverride),
                profile: InputClassifier.trimmedNonEmpty(profileOverride)
            )
        )
        args.append("doctor")
        do {
            doctorReport = try await runJSON(DoctorReport.self, args: args)
        } catch {
            statusNotice = error.localizedDescription
        }
        isRunningDoctor = false
    }

    func chooseLocalFile() {
        if let url = pickLocalFileURL() {
            inputText = url.path
            inputMode = .document
        }
    }

    func chooseCustomBinary() {
        if let url = pickLocalFileURL() {
            customSrzPath = url.path
            refreshBinaryInfo()
        }
    }

    private func pickLocalFileURL() -> URL? {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        return panel.runModal() == .OK ? panel.url : nil
    }

    func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    func shutdown() {
        tasks.values.forEach { $0.cancel() }
        tasks.removeAll()
        runner.terminateAll()
    }
}
