import Foundation
import Testing
@testable import SrzAppCore

@Test func decodesNDJSONStreamEvents() throws {
    let thinkLine = Data(#"{"type":"thinking","text":"Checking sections"}"#.utf8)
    if case .thinking(let text) = try StreamEventDecoder.decode(line: thinkLine, as: SummaryOutcome.self) {
        #expect(text == "Checking sections")
    } else {
        Issue.record("Expected thinking event")
    }

    let deltaLine = Data(#"{"type":"delta","text":"Hello "}"#.utf8)
    if case .delta(let text) = try StreamEventDecoder.decode(line: deltaLine, as: SummaryOutcome.self) {
        #expect(text == "Hello ")
    } else {
        Issue.record("Expected delta event")
    }

    let resultLine = Data(#"""
    {"type":"result","data":{"id":7,"title":"Example","target_type":"web","summary":"Body","word_count":12,"duration_ms":420,"cached":false}}
    """#.utf8)
    if case .result(let outcome) = try StreamEventDecoder.decode(line: resultLine, as: SummaryOutcome.self) {
        #expect(outcome.id == 7)
        #expect(outcome.title == "Example")
        #expect(outcome.targetType == "web")
        #expect(outcome.tags.isEmpty)
        #expect(outcome.wordCount == 12)
    } else {
        Issue.record("Expected summary result event")
    }

    let askLine = Data(#"""
    {"type":"result","data":{"title":"Notes","question":"Why?","answer":"Because.","chat_id":3,"sources":[{"id":7,"title":"Example"}]}}
    """#.utf8)
    if case .result(let ask) = try StreamEventDecoder.decode(line: askLine, as: AskOutcome.self) {
        #expect(ask.chatId == 3)
        #expect(ask.sources?.first?.id == 7)
        #expect(ask.answer == "Because.")
    } else {
        Issue.record("Expected ask result event")
    }
}

@Test func classifiesInputsAndGuardsFlagInjection() {
    let exists: (String) -> Bool = { $0 == "/tmp/notes.pdf" }
    #expect(InputClassifier.classify(rawInput: "https://example.com/post", mode: .auto, fileExists: exists) == .web)
    #expect(InputClassifier.classify(rawInput: "https://youtu.be/abc123", mode: .auto, fileExists: exists) == .youtube)
    #expect(InputClassifier.classify(rawInput: "https://example.com/paper.PDF?dl=1", mode: .auto, fileExists: exists) == .remotePDF)
    #expect(InputClassifier.classify(rawInput: "file:///tmp/notes.pdf", mode: .auto, fileExists: exists) == .document)
    #expect(InputClassifier.classify(rawInput: "plain notes here", mode: .auto, fileExists: exists) == .stdin)

    let opts = SummarizeOptions(
        baseURL: "http://localhost:9931/v1",
        model: "qwen",
        style: "bullets",
        tags: "rust, swift",
        noCache: true,
        author: "Herbert"
    )
    let bookCall = InputClassifier.buildSummarizeArgs(rawInput: "--weird-title", mode: .book, options: opts, fileExists: exists)
    #expect(bookCall.detected == .book)
    #expect(bookCall.stdinData == nil)
    #expect(bookCall.args.contains("--stream"))
    #expect(bookCall.args.contains("--no-cache"))
    #expect(bookCall.args.contains("--author"))
    #expect(bookCall.args.suffix(2) == ["--", "--weird-title"])

    let stdinCall = InputClassifier.buildSummarizeArgs(rawInput: "Hello world", mode: .auto, options: SummarizeOptions(), fileExists: exists)
    #expect(stdinCall.detected == .stdin)
    #expect(stdinCall.stdinData == Data("Hello world".utf8))

    let askID = InputClassifier.buildAskArgs(question: "-q?", target: .libraryID(9), options: opts)
    #expect(askID.contains("--id"))
    #expect(askID.contains("9"))
    #expect(!askID.contains("--focus"))
    #expect(!askID.contains("--style"))
    #expect(askID.suffix(2) == ["--", "-q?"])

    let askResume = InputClassifier.buildAskArgs(question: "More?", target: .resume(42), options: SummarizeOptions())
    #expect(askResume.contains("--resume"))
    #expect(askResume.contains("42"))
}

@Test func parsesMarkdownBlocksAndUnclosedStreamingFence() {
    let md = """
    # Heading

    Intro line
    second line.

    - One
    - Two

    1. First
    2. Second

    > Quote

    ---

    ```swift
    let x = 1
    """
    let blocks = MarkdownParser.parse(md)
    #expect(blocks.count == 7)
    #expect(blocks[0] == .heading(level: 1, text: "Heading"))
    #expect(blocks[1] == .paragraph("Intro line\nsecond line."))
    #expect(blocks[2] == .bulletList(["One", "Two"]))
    #expect(blocks[3] == .orderedList([OrderedListItem(number: 1, text: "First"), OrderedListItem(number: 2, text: "Second")]))
    #expect(blocks[4] == .blockquote("Quote"))
    #expect(blocks[5] == .divider)
    #expect(blocks[6] == .codeBlock(language: "swift", code: "let x = 1"))
}

@Test func resolvesBinaryPriorityAndRejectsBadCustomPath() {
    let custom = BinaryLocator.resolve(
        customPath: "/custom/srz",
        bundleURL: URL(fileURLWithPath: "/Applications/srz.app"),
        homeDirectory: "/Users/test",
        environmentPATH: "/usr/bin",
        isExecutable: { $0 == "/custom/srz" || $0 == "/Applications/srz.app/Contents/Helpers/srz" }
    )
    #expect(custom == .init(url: URL(fileURLWithPath: "/custom/srz"), source: .customOverride))

    let missingCustom = BinaryLocator.resolve(
        customPath: "/missing/srz",
        bundleURL: URL(fileURLWithPath: "/Applications/srz.app"),
        homeDirectory: "/Users/test",
        environmentPATH: "/usr/bin",
        isExecutable: { $0 == "/Applications/srz.app/Contents/Helpers/srz" }
    )
    #expect(missingCustom == nil)

    let bundled = BinaryLocator.resolve(
        bundleURL: URL(fileURLWithPath: "/Applications/srz.app"),
        homeDirectory: "/Users/test",
        environmentPATH: "/usr/bin",
        isExecutable: { $0 == "/Applications/srz.app/Contents/Helpers/srz" || $0 == "/Users/test/.cargo/bin/srz" }
    )
    #expect(bundled?.source == .appBundle)

    let fallback = BinaryLocator.resolve(
        bundleURL: URL(fileURLWithPath: "/Applications/srz.app"),
        homeDirectory: "/Users/test",
        environmentPATH: "/custom/bin:/usr/bin",
        isExecutable: { $0 == "/custom/bin/srz" }
    )
    #expect(fallback == .init(url: URL(fileURLWithPath: "/custom/bin/srz"), source: .systemFallback))
    #expect(BinaryLocator.Source.customOverride.displayName == "Custom")
    #expect(BinaryLocator.Source.appBundle.displayName == "Bundled")
    #expect(BinaryLocator.Source.systemFallback.displayName == "System")
}

@Test func formatsFriendlyModelNames() {
    let qwen = ModelInfo.formatDisplayName("unsloth/Qwen3-4B-Instruct-2507-GGUF:Q4_K_M")
    #expect(qwen.name == "Qwen3 4B")
    #expect(qwen.detail == "Q4_K_M · unsloth")

    let gemma = ModelInfo.formatDisplayName("unsloth/gemma-4-26B-A4B-it-GGUF:IQ4_XS")
    #expect(gemma.name == "Gemma 4 26B A4B")
    #expect(gemma.detail == "IQ4_XS · unsloth")

    let cohere = ModelInfo.formatDisplayName("ggml-org/cohere-transcribe-2.0-nano-GGUF:Q8_0")
    #expect(cohere.name == "Cohere Transcribe 2.0 Nano")
    #expect(cohere.detail == "Q8_0 · ggml-org")

    let ollama = ModelInfo.formatDisplayName("llama3.2:3b")
    #expect(ollama.name == "llama3.2")
    #expect(ollama.detail == "3b")

    let plain = ModelInfo.formatDisplayName("gpt-4o-mini")
    #expect(plain.name == "gpt-4o-mini")
    #expect(plain.detail == nil)

    let mistral = ModelInfo.formatDisplayName("mistral")
    #expect(mistral.name == "mistral")
    #expect(mistral.detail == nil)
}

@Test func detectsAmbiguousAutoInputs() {
    let exists: (String) -> Bool = { $0 == "/tmp/notes.pdf" }

    #expect(InputClassifier.detectAmbiguity(rawInput: "https://example.com/post", mode: .auto, fileExists: exists) == nil)
    #expect(InputClassifier.detectAmbiguity(rawInput: "/tmp/notes.pdf", mode: .auto, fileExists: exists) == nil)
    #expect(InputClassifier.detectAmbiguity(rawInput: "Dune", mode: .book, fileExists: exists) == nil)
    #expect(InputClassifier.detectAmbiguity(rawInput: "This is a complete sentence describing something clearly.", mode: .auto, fileExists: exists) == nil)
    #expect(InputClassifier.detectAmbiguity(rawInput: "Line one\nLine two", mode: .auto, fileExists: exists) == nil)

    #expect(InputClassifier.detectAmbiguity(rawInput: "example.com/post", mode: .auto, fileExists: exists) == .bareDomain(suggestedURL: "https://example.com/post"))
    #expect(InputClassifier.detectAmbiguity(rawInput: "~/missing.pdf", mode: .auto, fileExists: exists) == .missingFile(path: InputClassifier.expandTilde("~/missing.pdf")))
    #expect(InputClassifier.detectAmbiguity(rawInput: "file:///tmp/nope.pdf", mode: .auto, fileExists: exists) == .missingFile(path: "/tmp/nope.pdf"))
    #expect(InputClassifier.detectAmbiguity(rawInput: "Dune", mode: .auto, fileExists: exists) == .shortPhrase)
    #expect(InputClassifier.detectAmbiguity(rawInput: "rust", mode: .auto, fileExists: exists) == .shortPhrase)
    #expect(InputClassifier.detectAmbiguity(rawInput: "paper.pdf", mode: .auto, fileExists: exists) != .bareDomain(suggestedURL: "https://paper.pdf"))
}
