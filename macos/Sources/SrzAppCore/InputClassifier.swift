import Foundation

public enum InputClassifier {
    private static let maxURLLength = 8192
    private static let maxPathLength = 4096

    public enum DetectedKind: String, Sendable, Equatable {
        case web
        case youtube
        case remotePDF
        case document
        case book
        case news
        case stdin

        public var label: String {
            switch self {
            case .web: "Webpage"
            case .youtube: "YouTube"
            case .remotePDF: "Remote PDF"
            case .document: "Document"
            case .book: "Book"
            case .news: "News"
            case .stdin: "Text"
            }
        }

        public var symbolName: String {
            switch self {
            case .web: "globe"
            case .youtube: "play.rectangle"
            case .remotePDF: "doc.text"
            case .document: "doc"
            case .book: "book"
            case .news: "newspaper"
            case .stdin: "text.alignleft"
            }
        }

        var subcommand: String {
            switch self {
            case .web, .youtube, .remotePDF: "web"
            case .document: "document"
            case .book: "book"
            case .news: "news"
            case .stdin: "stdin"
            }
        }
    }

    public static func isRegularFile(at path: String, fileManager: FileManager = .default) -> Bool {
        var isDir: ObjCBool = false
        return fileManager.fileExists(atPath: path, isDirectory: &isDir) && !isDir.boolValue
    }

    public static func expandTilde(_ path: String) -> String {
        guard path.hasPrefix("~") else { return path }
        return (path as NSString).expandingTildeInPath
    }

    static func looksLikeFilePath(_ trimmed: String) -> Bool {
        guard !trimmed.isEmpty,
              trimmed.count <= maxPathLength,
              !trimmed.contains("\n"),
              !trimmed.contains("\r")
        else { return false }
        return trimmed.hasPrefix("/")
            || trimmed.hasPrefix("~/")
            || trimmed.hasPrefix("./")
            || trimmed.hasPrefix("../")
            || trimmed.range(of: "file://", options: [.anchored, .caseInsensitive]) != nil
    }

    static func normalizeFilePath(_ raw: String) -> String? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed.count <= maxPathLength, !trimmed.contains("\n"), !trimmed.contains("\r") else {
            return nil
        }
        if trimmed.range(of: "file://", options: [.anchored, .caseInsensitive]) != nil,
           let url = URL(string: trimmed),
           url.isFileURL
        {
            return url.path
        }
        return expandTilde(trimmed)
    }

    public static func isSafeExternalURL(_ url: URL) -> Bool {
        guard let scheme = url.scheme?.lowercased(),
              scheme == "http" || scheme == "https",
              let host = url.host,
              !host.isEmpty
        else { return false }
        return true
    }

    public static func isHTTPURL(_ raw: String) -> Bool {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              trimmed.count <= maxURLLength,
              trimmed.range(of: "http://", options: [.anchored, .caseInsensitive]) != nil
                || trimmed.range(of: "https://", options: [.anchored, .caseInsensitive]) != nil,
              !trimmed.contains(where: \.isWhitespace),
              let components = URLComponents(string: trimmed),
              let host = components.host, !host.isEmpty
        else { return false }
        return true
    }

    static func isYouTubeURL(_ raw: String) -> Bool {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count <= maxURLLength,
              let components = URLComponents(string: trimmed),
              let host = components.host?.lowercased()
        else { return false }
        return host == "youtu.be"
            || host == "youtube.com"
            || host.hasSuffix(".youtube.com")
    }

    static func isPDFURL(_ raw: String) -> Bool {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count <= maxURLLength else { return false }
        let clean = trimmed.split(whereSeparator: { $0 == "?" || $0 == "#" }).first ?? trimmed[...]
        return clean.range(of: ".pdf", options: [.anchored, .backwards, .caseInsensitive]) != nil
    }

    public static func classify(
        rawInput: String,
        mode: InputMode,
        fileExists: (String) -> Bool = { isRegularFile(at: $0) }
    ) -> DetectedKind {
        let trimmed = rawInput.trimmingCharacters(in: .whitespacesAndNewlines)
        switch mode {
        case .web:
            if isYouTubeURL(trimmed) { return .youtube }
            if isPDFURL(trimmed) { return .remotePDF }
            return .web
        case .document:
            return .document
        case .book:
            return .book
        case .news:
            return .news
        case .stdin:
            return .stdin
        case .auto:
            if isHTTPURL(trimmed) {
                if isYouTubeURL(trimmed) { return .youtube }
                if isPDFURL(trimmed) { return .remotePDF }
                return .web
            }
            // Only stat path-like strings so typing regular prose never touches the filesystem.
            if looksLikeFilePath(trimmed), let path = normalizeFilePath(trimmed), fileExists(path) {
                return .document
            }
            return .stdin
        }
    }

    public enum Ambiguity: Sendable, Equatable {
        case bareDomain(suggestedURL: String)
        case missingFile(path: String)
        case shortPhrase
    }

    private static let documentExtensions: Set<String> = [
        "pdf", "epub", "docx", "doc", "txt", "md", "markdown", "rtf", "csv", "html", "htm", "json", "xml",
    ]

    public static func detectAmbiguity(
        rawInput: String,
        mode: InputMode,
        fileExists: (String) -> Bool = { isRegularFile(at: $0) }
    ) -> Ambiguity? {
        guard mode == .auto else { return nil }
        let trimmed = rawInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !isHTTPURL(trimmed) else { return nil }

        if looksLikeFilePath(trimmed) {
            if let path = normalizeFilePath(trimmed), !fileExists(path) {
                return .missingFile(path: path)
            }
            return nil
        }

        let singleLine = !trimmed.contains("\n") && !trimmed.contains("\r")
        if singleLine && trimmed.count <= maxURLLength && !trimmed.contains(where: \.isWhitespace) && trimmed.contains(".") {
            let hostPart = trimmed.split(whereSeparator: { $0 == "/" || $0 == "?" || $0 == "#" }).first.map(String.init) ?? trimmed
            let labels = hostPart.split(separator: ".", omittingEmptySubsequences: false)
            if labels.count >= 2,
               let tld = labels.last?.lowercased(),
               !documentExtensions.contains(tld),
               tld.count >= 2,
               tld.allSatisfy(\.isLetter),
               labels.allSatisfy({ !$0.isEmpty && $0.allSatisfy { $0.isLetter || $0.isNumber || $0 == "-" } })
            {
                return .bareDomain(suggestedURL: "https://\(trimmed)")
            }
        }

        if singleLine && trimmed.count <= 80 {
            let words = trimmed.split(whereSeparator: \.isWhitespace)
            let endsSentence = trimmed.last.map { ".!?".contains($0) } ?? false
            if (1...6).contains(words.count) && !endsSentence {
                return .shortPhrase
            }
        }

        return nil
    }

    // Use --flag=value equals syntax throughout so leading-dash user values cannot inject CLI flags.
    public static func appendGlobalFlags(to args: inout [String], options: SummarizeOptions) {
        if let baseURL = trimmedNonEmpty(options.baseURL) {
            args.append("--base-url=\(baseURL)")
        }
        if let profile = trimmedNonEmpty(options.profile) {
            args.append("--profile=\(profile)")
        }
        if let model = trimmedNonEmpty(options.model) {
            args.append("--model=\(model)")
        }
        if let style = trimmedNonEmpty(options.style) {
            args.append("--style=\(style)")
        }
        if let lang = trimmedNonEmpty(options.lang) {
            args.append("--lang=\(lang)")
        }
        if let focus = trimmedNonEmpty(options.focus) {
            args.append("--focus=\(focus)")
        }
        if options.noCache {
            args.append("--no-cache")
        }
    }

    public static func buildSummarizeArgs(
        rawInput: String,
        mode: InputMode,
        options: SummarizeOptions,
        stream: Bool = true,
        fileExists: (String) -> Bool = { isRegularFile(at: $0) }
    ) -> (args: [String], stdinData: Data?, detected: DetectedKind) {
        let trimmed = rawInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let detected = classify(rawInput: rawInput, mode: mode, fileExists: fileExists)
        var args: [String] = ["--json"]
        if stream { args.append("--stream") }
        appendGlobalFlags(to: &args, options: options)

        let tags = parseTags(options.tags)
        args.append(detected.subcommand)
        for tag in tags {
            args.append("--tag=\(tag)")
        }

        switch detected {
        case .stdin:
            return (args, Data(rawInput.utf8), detected)
        case .book:
            if let author = trimmedNonEmpty(options.author) {
                args.append("--author=\(author)")
            }
            args.append(contentsOf: ["--", trimmed])
            return (args, nil, detected)
        case .document:
            let resolved = normalizeFilePath(trimmed) ?? trimmed
            args.append(contentsOf: ["--", resolved])
            return (args, nil, detected)
        case .web, .youtube, .remotePDF, .news:
            args.append(contentsOf: ["--", trimmed])
            return (args, nil, detected)
        }
    }

    public enum AskTarget: Sendable, Equatable {
        case resume(Int64)
        case libraryID(Int64)
        case web(String)
        case document(String)
        case book(title: String, author: String?)
        case latest
    }

    public static func buildAskArgs(
        question: String,
        target: AskTarget,
        options: SummarizeOptions,
        stream: Bool = true
    ) -> [String] {
        var args: [String] = ["--json"]
        if stream { args.append("--stream") }
        var askOpts = options
        askOpts.focus = nil
        askOpts.noCache = false
        askOpts.style = nil
        appendGlobalFlags(to: &args, options: askOpts)
        args.append("ask")

        switch target {
        case .resume(let id):
            args.append("--resume=\(id)")
        case .libraryID(let id):
            args.append("--id=\(id)")
        case .web(let url):
            args.append("--web=\(url)")
        case .document(let path):
            args.append("--document=\(normalizeFilePath(path) ?? path)")
        case .book(let title, let author):
            args.append("--book=\(title)")
            if let author = trimmedNonEmpty(author) {
                args.append("--author=\(author)")
            }
        case .latest:
            break
        }

        args.append(contentsOf: ["--", question.trimmingCharacters(in: .whitespacesAndNewlines)])
        return args
    }

    static func parseTags(_ raw: String) -> [String] {
        raw.split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
    }

    public static func trimmedNonEmpty(_ raw: String?) -> String? {
        guard let raw else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }
}
