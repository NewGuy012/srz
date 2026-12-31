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

    // `srz --json show` omits `cached`; verify decoding succeeds and defaults `isCached` to false.
    let showLine = Data(#"""
    {"type":"result","data":{"id":7,"title":"Example","target_type":"web","summary":"Body","word_count":12,"duration_ms":420}}
    """#.utf8)
    if case .result(let outcome) = try StreamEventDecoder.decode(line: showLine, as: SummaryOutcome.self) {
        #expect(outcome.id == 7)
        #expect(outcome.title == "Example")
        #expect(outcome.targetType == "web")
        #expect(!outcome.isCached)
        #expect(outcome.wordCount == 12)
    } else {
        Issue.record("Expected summary result event")
    }

    let askLine = Data(#"""
    {"type":"result","data":{"title":"Notes","question":"Why?","answer":"Because.","chat_id":3}}
    """#.utf8)
    if case .result(let ask) = try StreamEventDecoder.decode(line: askLine, as: AskOutcome.self) {
        #expect(ask.chatId == 3)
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
    #expect(!InputClassifier.isRegularFile(at: "/tmp"))
    #expect(InputClassifier.classify(rawInput: "/tmp", mode: .auto) == .stdin)

    let opts = SummarizeOptions(
        baseURL: "http://localhost:9931/v1",
        model: "qwen",
        style: "bullets",
        focus: "--help",
        tags: "-t, swift",
        noCache: true,
        author: "-Herbert"
    )
    let bookCall = InputClassifier.buildSummarizeArgs(rawInput: "--weird-title", mode: .book, options: opts, fileExists: exists)
    #expect(bookCall.detected == .book)
    #expect(bookCall.stdinData == nil)
    #expect(bookCall.args.contains("--stream"))
    #expect(bookCall.args.contains("--no-cache"))
    #expect(bookCall.args.contains("--focus=--help"))
    #expect(bookCall.args.contains("--tag=-t"))
    #expect(bookCall.args.contains("--author=-Herbert"))
    #expect(bookCall.args.suffix(2) == ["--", "--weird-title"])

    let stdinCall = InputClassifier.buildSummarizeArgs(rawInput: "Hello world", mode: .auto, options: SummarizeOptions(), fileExists: exists)
    #expect(stdinCall.detected == .stdin)
    #expect(stdinCall.stdinData == Data("Hello world".utf8))

    let askID = InputClassifier.buildAskArgs(question: "-q?", target: .libraryID(9), options: opts)
    #expect(askID.contains("--id=9"))
    #expect(!askID.contains(where: { $0.hasPrefix("--focus") }))
    #expect(!askID.contains(where: { $0.hasPrefix("--style") }))
    #expect(askID.suffix(2) == ["--", "-q?"])

    let askResume = InputClassifier.buildAskArgs(question: "More?", target: .resume(42), options: SummarizeOptions())
    #expect(askResume.contains("--resume=42"))
}

@Test func parsesMarkdownAndSanitizesUnsafeLinks() {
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

    let attributed = MarkdownParser.inlineAttributed(
        "[ok](https://example.com) [calc](file:///System/Applications/Calculator.app) [sc](shortcuts://run-shortcut?name=x) [smb](smb://evil/share) [js](javascript:alert(1))"
    )
    let links = attributed.runs[\.link].compactMap(\.0)
    #expect(links == [URL(string: "https://example.com")!])
}

@Test func resolvesBinaryPriorityAndRejectsRelativePaths() {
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

    let relativeCustom = BinaryLocator.resolve(
        customPath: "./srz",
        bundleURL: URL(fileURLWithPath: "/Applications/srz.app"),
        homeDirectory: "/Users/test",
        environmentPATH: "/usr/bin",
        isExecutable: { _ in true }
    )
    #expect(relativeCustom == nil)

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
        environmentPATH: ".:./bin:/custom/bin:/usr/bin",
        isExecutable: { $0 == "./srz" || $0 == "./bin/srz" || $0 == "/custom/bin/srz" }
    )
    #expect(fallback == .init(url: URL(fileURLWithPath: "/custom/bin/srz"), source: .systemFallback))
}

@Test func formatsFriendlyModelNames() {
    let qwen = ModelInfo.formatDisplayName("unsloth/Qwen3-4B-Instruct-2507-GGUF:Q4_K_M")
    #expect(qwen.name == "Qwen3 4B")
    #expect(qwen.detail == "Q4_K_M · unsloth")

    let ollama = ModelInfo.formatDisplayName("llama3.2:3b")
    #expect(ollama.name == "llama3.2")
    #expect(ollama.detail == "3b")

    let plain = ModelInfo.formatDisplayName("gpt-4o-mini")
    #expect(plain.name == "gpt-4o-mini")
    #expect(plain.detail == nil)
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
    #expect(InputClassifier.detectAmbiguity(rawInput: "paper.pdf", mode: .auto, fileExists: exists) != .bareDomain(suggestedURL: "https://paper.pdf"))
}

@Test func streamsChunkedNDJSONAndFlushesUnterminatedTail() async throws {
    let runner = SrzRunner()
    let script = #"""
    printf '%s\n' '{"type":"thinking","text":"step"}'
    printf '%s' '{"type":"delta",'
    sleep 0.02
    printf '%s\n' '"text":"hi"}'
    printf '%s' '{"type":"result","data":{"id":9,"title":"T","target_type":"web","summary":"Done","word_count":1,"duration_ms":5,"cached":true}}'
    """#

    var thinking = ""
    var deltas = ""
    var result: SummaryOutcome?
    let stream = runner.streamEvents(
        args: ["-c", script],
        resultType: SummaryOutcome.self,
        customBinaryPath: "/bin/sh"
    )
    for try await event in stream {
        switch event {
        case .thinking(let t): thinking += t
        case .delta(let d): deltas += d
        case .result(let r): result = r
        }
    }

    #expect(thinking == "step")
    #expect(deltas == "hi")
    #expect(result?.id == 9)
    #expect(result?.isCached == true)
    #expect(result?.summary == "Done")
}

@Test func handlesSubprocessErrorsCancellationAndLineCap() async {
    let runner = SrzRunner()

    // Non-zero exit propagates stderr message cleanly.
    do {
        _ = try await runner.runRaw(args: ["-c", "echo boom >&2; exit 7"], customBinaryPath: "/bin/sh")
        Issue.record("Expected commandFailed")
    } catch let error as SrzError {
        if case .commandFailed(let status, let message) = error {
            #expect(status == 7)
            #expect(message == "boom")
        } else {
            Issue.record("Unexpected SrzError: \(error)")
        }
    } catch {
        Issue.record("Unexpected error: \(error)")
    }

    // Task cancellation terminates a long-running child promptly.
    let cancelTask = Task {
        try await runner.runRaw(args: ["-c", "sleep 10"], customBinaryPath: "/bin/sh")
    }
    try? await Task.sleep(for: .milliseconds(50))
    cancelTask.cancel()
    do {
        _ = try await cancelTask.value
        Issue.record("Expected CancellationError")
    } catch is CancellationError {
        // Expected
    } catch {
        Issue.record("Expected CancellationError, got \(error)")
    }

    // Streaming line-length cap prevents unbounded memory growth on unterminated lines.
    let cappedRunner = SrzRunner(maxStreamLineBytes: 64)
    do {
        let stream = cappedRunner.streamEvents(
            args: ["-c", "printf '%0120d' 0"],
            resultType: SummaryOutcome.self,
            customBinaryPath: "/bin/sh"
        )
        for try await _ in stream {}
        Issue.record("Expected decodingFailed on line cap overflow")
    } catch let error as SrzError {
        if case .decodingFailed = error {
            // Expected
        } else {
            Issue.record("Expected decodingFailed, got \(error)")
        }
    } catch {
        Issue.record("Unexpected error: \(error)")
    }
}
