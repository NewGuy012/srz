import Foundation

public struct OrderedListItem: Sendable, Equatable {
    public let number: Int
    public let text: String

    public init(number: Int, text: String) {
        self.number = number
        self.text = text
    }
}

public enum MarkdownBlock: Sendable, Equatable {
    case heading(level: Int, text: String)
    case paragraph(String)
    case bulletList([String])
    case orderedList([OrderedListItem])
    case blockquote(String)
    case codeBlock(language: String?, code: String)
    case divider
}

public enum MarkdownParser {
    public static func parse(_ markdown: String) -> [MarkdownBlock] {
        let lines = markdown.replacingOccurrences(of: "\r\n", with: "\n")
            .split(separator: "\n", omittingEmptySubsequences: false)
            .map(String.init)
        var blocks: [MarkdownBlock] = []
        var i = 0

        while i < lines.count {
            let line = lines[i]
            let trimmed = line.trimmingCharacters(in: .whitespaces)

            if trimmed.isEmpty {
                i += 1
                continue
            }

            if let (fenceMarker, fenceLen, language) = parseFenceOpen(trimmed) {
                var codeLines: [String] = []
                i += 1
                while i < lines.count {
                    let innerTrimmed = lines[i].trimmingCharacters(in: .whitespaces)
                    if isFenceClose(innerTrimmed, marker: fenceMarker, minLength: fenceLen) {
                        i += 1
                        break
                    }
                    codeLines.append(lines[i])
                    i += 1
                }
                blocks.append(.codeBlock(language: language, code: codeLines.joined(separator: "\n")))
                continue
            }

            if isDivider(trimmed) {
                blocks.append(.divider)
                i += 1
                continue
            }

            if let (level, text) = parseHeading(trimmed) {
                blocks.append(.heading(level: level, text: text))
                i += 1
                continue
            }

            if trimmed.hasPrefix(">") {
                var quoteLines: [String] = []
                while i < lines.count {
                    let qTrim = lines[i].trimmingCharacters(in: .whitespaces)
                    guard qTrim.hasPrefix(">") else { break }
                    var content = String(qTrim.dropFirst())
                    if content.hasPrefix(" ") { content.removeFirst() }
                    quoteLines.append(content)
                    i += 1
                }
                blocks.append(.blockquote(quoteLines.joined(separator: "\n")))
                continue
            }

            if let firstBullet = parseBulletItem(trimmed) {
                var items = [firstBullet]
                i += 1
                while i < lines.count {
                    let nextTrim = lines[i].trimmingCharacters(in: .whitespaces)
                    if let nextBullet = parseBulletItem(nextTrim) {
                        items.append(nextBullet)
                        i += 1
                    } else {
                        break
                    }
                }
                blocks.append(.bulletList(items))
                continue
            }

            if let firstOrdered = parseOrderedItem(trimmed) {
                var items = [firstOrdered]
                i += 1
                while i < lines.count {
                    let nextTrim = lines[i].trimmingCharacters(in: .whitespaces)
                    if let nextOrdered = parseOrderedItem(nextTrim) {
                        items.append(nextOrdered)
                        i += 1
                    } else {
                        break
                    }
                }
                blocks.append(.orderedList(items))
                continue
            }

            var paraLines = [trimmed]
            i += 1
            while i < lines.count {
                let nextTrim = lines[i].trimmingCharacters(in: .whitespaces)
                if nextTrim.isEmpty
                    || parseFenceOpen(nextTrim) != nil
                    || isDivider(nextTrim)
                    || parseHeading(nextTrim) != nil
                    || nextTrim.hasPrefix(">")
                    || parseBulletItem(nextTrim) != nil
                    || parseOrderedItem(nextTrim) != nil
                {
                    break
                }
                paraLines.append(nextTrim)
                i += 1
            }
            blocks.append(.paragraph(paraLines.joined(separator: "\n")))
        }

        return blocks
    }

    private static func parseFenceOpen(_ line: String) -> (Character, Int, String?)? {
        guard let marker = line.first, marker == "`" || marker == "~" else { return nil }
        let count = line.prefix(while: { $0 == marker }).count
        guard count >= 3 else { return nil }
        let rest = line.dropFirst(count).trimmingCharacters(in: .whitespaces)
        if marker == "`" && rest.contains("`") { return nil }
        return (marker, count, rest.isEmpty ? nil : rest)
    }

    private static func isFenceClose(_ line: String, marker: Character, minLength: Int) -> Bool {
        guard line.first == marker else { return false }
        let count = line.prefix(while: { $0 == marker }).count
        return count >= minLength && line.dropFirst(count).trimmingCharacters(in: .whitespaces).isEmpty
    }

    private static func isDivider(_ line: String) -> Bool {
        let stripped = line.replacingOccurrences(of: " ", with: "")
        guard stripped.count >= 3, let ch = stripped.first, ch == "-" || ch == "*" || ch == "_" else {
            return false
        }
        return stripped.allSatisfy { $0 == ch }
    }

    private static func parseHeading(_ line: String) -> (Int, String)? {
        let hashes = line.prefix(while: { $0 == "#" }).count
        guard (1...6).contains(hashes) else { return nil }
        let after = line.dropFirst(hashes)
        guard after.first == " " || after.isEmpty else { return nil }
        let text = after.trimmingCharacters(in: .whitespaces)
        return (hashes, text)
    }

    private static func parseBulletItem(_ line: String) -> String? {
        for prefix in ["- ", "* ", "+ "] where line.hasPrefix(prefix) {
            return String(line.dropFirst(prefix.count))
        }
        return nil
    }

    private static func parseOrderedItem(_ line: String) -> OrderedListItem? {
        let digits = line.prefix(while: \.isNumber)
        guard !digits.isEmpty, let num = Int(digits) else { return nil }
        let after = line.dropFirst(digits.count)
        guard after.hasPrefix(". ") || after.hasPrefix(") ") else { return nil }
        return OrderedListItem(number: num, text: String(after.dropFirst(2)))
    }

    public static func inlineAttributed(_ raw: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace
        )
        guard var parsed = try? AttributedString(markdown: raw, options: options) else {
            return AttributedString(raw)
        }
        // Strip non-HTTP(S) links so prompt-injected summaries cannot launch file://, smb://, or app schemes.
        let unsafeRanges = parsed.runs[\.link].compactMap { link, range -> Range<AttributedString.Index>? in
            guard let link, !InputClassifier.isSafeExternalURL(link) else { return nil }
            return range
        }
        for range in unsafeRanges {
            parsed[range].link = nil
        }
        return parsed
    }
}
