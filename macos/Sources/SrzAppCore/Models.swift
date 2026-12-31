import Foundation

public enum InputMode: String, CaseIterable, Identifiable, Sendable {
    case auto
    case web
    case document
    case book
    case news
    case stdin

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .auto: "Auto"
        case .web: "Web"
        case .document: "File"
        case .book: "Book"
        case .news: "News"
        case .stdin: "Text"
        }
    }

    public var symbolName: String {
        switch self {
        case .auto: "wand.and.stars"
        case .web: "globe"
        case .document: "doc"
        case .book: "book"
        case .news: "newspaper"
        case .stdin: "text.alignleft"
        }
    }
}

public struct SummarizeOptions: Sendable, Equatable {
    public var baseURL: String?
    public var model: String?
    public var profile: String?
    public var style: String?
    public var lang: String?
    public var focus: String?
    public var tags: String
    public var noCache: Bool
    public var author: String?

    public init(
        baseURL: String? = nil,
        model: String? = nil,
        profile: String? = nil,
        style: String? = nil,
        lang: String? = nil,
        focus: String? = nil,
        tags: String = "",
        noCache: Bool = false,
        author: String? = nil
    ) {
        self.baseURL = baseURL
        self.model = model
        self.profile = profile
        self.style = style
        self.lang = lang
        self.focus = focus
        self.tags = tags
        self.noCache = noCache
        self.author = author
    }
}

public struct SummaryOutcome: Decodable, Sendable, Equatable, Identifiable {
    public let id: Int64?
    public let title: String
    public let author: String?
    public let url: String?
    public let targetType: String
    public let summary: String
    public let reasoning: String?
    public let wordCount: Int
    public let durationMs: UInt64
    public let tokensPerSecond: Double?
    public let cached: Bool?

    // `srz --json show` omits `cached` because LibraryItem only carries saved metadata.
    public var isCached: Bool { cached ?? false }
}

public struct AskOutcome: Decodable, Sendable, Equatable {
    public let answer: String
    public let chatId: Int64?
}

public struct HistoryEntry: Decodable, Sendable, Equatable, Identifiable {
    public let id: Int64
    public let targetType: String
    public let title: String
    public let style: String
    public let model: String
    public let wordCount: Int
    public let createdAt: String
    public let tags: [String]?
}

public struct SearchResult: Decodable, Sendable, Equatable, Identifiable {
    public let id: Int64
    public let targetType: String
    public let title: String
    public let snippet: String
    public let createdAt: String
    public let tags: [String]?
}

public struct ModelInfo: Decodable, Sendable, Equatable, Identifiable {
    public struct Status: Decodable, Sendable, Equatable {
        public let value: String?
    }

    public struct Meta: Decodable, Sendable, Equatable {
        public let nCtx: Int?
    }

    public let id: String
    public let status: Status?
    public let meta: Meta?
    public let contextLength: Int?
    public let maxModelLen: Int?

    public var isLoaded: Bool {
        status?.value?.lowercased() == "loaded"
    }

    public var contextWindow: Int? {
        if let n = meta?.nCtx, n > 0 { return n }
        if let n = contextLength, n > 0 { return n }
        if let n = maxModelLen, n > 0 { return n }
        return nil
    }

    public var displayName: String {
        Self.formatDisplayName(id).name
    }

    public var displayDetail: String? {
        Self.formatDisplayName(id).detail
    }

    public static func formatDisplayName(_ rawId: String) -> (name: String, detail: String?) {
        let trimmed = rawId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return (rawId, nil) }

        let quant: String?
        let withoutQuant: String
        if let colon = trimmed.lastIndex(of: ":"),
           colon > trimmed.startIndex,
           trimmed.index(after: colon) < trimmed.endIndex
        {
            withoutQuant = String(trimmed[..<colon])
            let tag = String(trimmed[trimmed.index(after: colon)...])
            quant = tag.isEmpty ? nil : tag
        } else {
            withoutQuant = trimmed
            quant = nil
        }

        let owner: String?
        let repoName: String
        if let slash = withoutQuant.lastIndex(of: "/") {
            let prefix = String(withoutQuant[..<slash])
            owner = prefix.isEmpty ? nil : prefix
            repoName = String(withoutQuant[withoutQuant.index(after: slash)...])
        } else {
            owner = nil
            repoName = withoutQuant
        }

        let isGGUF = repoName.lowercased().hasSuffix("-gguf") || repoName.lowercased().hasSuffix("_gguf")
        let displayStem: String
        if owner != nil || isGGUF {
            var tokens = repoName
                .split(whereSeparator: { $0 == "-" || $0 == "_" })
                .map(String.init)
            if tokens.last?.lowercased() == "gguf" {
                tokens.removeLast()
            }
            var filtered: [String] = []
            var skipDateAfterInstruct = false
            for token in tokens {
                let lower = token.lowercased()
                if lower == "instruct" {
                    skipDateAfterInstruct = true
                    continue
                }
                if skipDateAfterInstruct && token.count == 4 && token.allSatisfy(\.isNumber) {
                    skipDateAfterInstruct = false
                    continue
                }
                skipDateAfterInstruct = false
                if lower == "it" { continue }
                if token.allSatisfy({ $0.isLetter && $0.isLowercase }) {
                    filtered.append(token.prefix(1).uppercased() + token.dropFirst())
                } else {
                    filtered.append(token)
                }
            }
            displayStem = filtered.isEmpty ? repoName : filtered.joined(separator: " ")
        } else {
            displayStem = repoName
        }

        let detailParts = [quant, owner].compactMap { $0 }.filter { !$0.isEmpty }
        let detail = detailParts.isEmpty ? nil : detailParts.joined(separator: " · ")
        return (displayStem, detail)
    }
}

public struct ConfigSnapshot: Decodable, Sendable, Equatable {
    public let baseUrl: String
    public let model: String?
    public let style: String
    public let configPath: String
    public let configExists: Bool
    public let profiles: [String]
    public let customStyles: [String]
    public let feedBundles: [String]
}

public struct DoctorReport: Decodable, Sendable, Equatable {
    public struct Hardware: Decodable, Sendable, Equatable {
        public let device: String
        public let totalMemoryGb: Double
        public let recommendedContextDisplay: String
    }

    public struct Capabilities: Decodable, Sendable, Equatable {
        public let nCtx: Int
        public let backendKind: String
    }

    public struct LLM: Decodable, Sendable, Equatable {
        public let endpoint: String
        public let reachable: Bool
        public let capabilities: Capabilities?
    }

    public struct Database: Decodable, Sendable, Equatable {
        public let healthy: Bool
        public let totalSummaries: Int
    }

    public let hardware: Hardware
    public let llm: LLM
    public let database: Database
}

public enum StreamEvent<ResultValue: Decodable & Sendable>: Sendable {
    case thinking(String)
    case delta(String)
    case result(ResultValue)
}

public enum StreamEventDecoder {
    private struct Envelope<ResultValue: Decodable>: Decodable {
        let type: String
        let text: String?
        let data: ResultValue?
    }

    public static func makeDecoder() -> JSONDecoder {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return decoder
    }

    public static func decode<ResultValue: Decodable & Sendable>(
        line: Data,
        as resultType: ResultValue.Type,
        decoder: JSONDecoder = makeDecoder()
    ) throws -> StreamEvent<ResultValue>? {
        let trimmed = line.drop(while: { $0 == 0x20 || $0 == 0x09 || $0 == 0x0D })
        guard !trimmed.isEmpty else { return nil }
        let env = try decoder.decode(Envelope<ResultValue>.self, from: Data(trimmed))
        switch env.type {
        case "thinking":
            return env.text.map { .thinking($0) }
        case "delta":
            return env.text.map { .delta($0) }
        case "result":
            guard let data = env.data else {
                throw SrzError.decodingFailed("Stream result event missing 'data' payload")
            }
            return .result(data)
        default:
            return nil
        }
    }
}

public enum SrzError: LocalizedError, Sendable {
    case binaryNotFound(customPath: String?)
    case commandFailed(status: Int32, message: String)
    case decodingFailed(String)

    public var errorDescription: String? {
        switch self {
        case .binaryNotFound(let customPath):
            if let customPath, !customPath.isEmpty {
                return "srz executable not found or not executable at: \(customPath)"
            }
            return "Could not find the srz CLI executable. Reinstall the app or set a custom srz path in Settings."
        case .commandFailed(let status, let message):
            let clean = message.trimmingCharacters(in: .whitespacesAndNewlines)
            return clean.isEmpty ? "srz exited with status \(status)" : clean
        case .decodingFailed(let detail):
            return "Failed to parse srz output: \(detail)"
        }
    }
}
