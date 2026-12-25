import Foundation

/// Pure Swift AST parser for assistant/user Markdown.
///
/// Renders strictly to native SwiftUI views (no WebView / HTML evaluation),
/// eliminating script or markup injection risks.
public enum MarkdownBlock: Equatable, Sendable {
    case heading(level: Int, spans: [MarkdownInline])
    case paragraph(spans: [MarkdownInline])
    case bulletList(items: [[MarkdownInline]])
    case orderedList(start: Int, items: [[MarkdownInline]])
    case codeBlock(language: String?, code: String)
    case blockquote(blocks: [MarkdownBlock])
    case thematicBreak
}

public enum MarkdownInline: Equatable, Sendable {
    case text(String)
    case code(String)
    case strong([MarkdownInline])
    case emphasis([MarkdownInline])
    case strikethrough([MarkdownInline])
    case link(label: String, url: String)
}

public enum MarkdownParser {
    private static let allowedLinkSchemes: Set<String> = ["http", "https", "mailto"]

    public static func parse(_ markdown: String) -> [MarkdownBlock] {
        let normalized = markdown
            .replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
        let lines = normalized.components(separatedBy: "\n")
        return parseBlocks(lines)
    }

    private static func parseBlocks(_ lines: [String]) -> [MarkdownBlock] {
        var blocks: [MarkdownBlock] = []
        var index = 0

        while index < lines.count {
            let line = lines[index]
            let trimmed = line.trimmingCharacters(in: .whitespaces)

            if trimmed.isEmpty {
                index += 1
                continue
            }

            // Fenced code block (``` or ~~~), including unclosed streaming fences.
            if let fence = parseFenceOpen(trimmed) {
                var codeLines: [String] = []
                index += 1
                while index < lines.count {
                    let candidate = lines[index]
                    if isFenceClose(candidate, char: fence.char, minCount: fence.count) {
                        index += 1
                        break
                    }
                    codeLines.append(candidate)
                    index += 1
                }
                blocks.append(.codeBlock(
                    language: fence.language,
                    code: codeLines.joined(separator: "\n")
                ))
                continue
            }

            // ATX heading (# through ######).
            if let heading = parseHeading(trimmed) {
                blocks.append(.heading(level: heading.level, spans: parseInline(heading.text)))
                index += 1
                continue
            }

            // Thematic break (---, ***, ___).
            if isThematicBreak(trimmed) {
                blocks.append(.thematicBreak)
                index += 1
                continue
            }

            // Blockquote (> ...).
            if trimmed.hasPrefix(">") {
                var quoteLines: [String] = []
                while index < lines.count {
                    let qTrim = lines[index].trimmingCharacters(in: .whitespaces)
                    guard qTrim.hasPrefix(">") else { break }
                    var stripped = String(qTrim.dropFirst())
                    if stripped.hasPrefix(" ") {
                        stripped.removeFirst()
                    }
                    quoteLines.append(stripped)
                    index += 1
                }
                blocks.append(.blockquote(blocks: parseBlocks(quoteLines)))
                continue
            }

            // Unordered list (- , * , + ).
            if parseBulletItem(line) != nil {
                var items: [[MarkdownInline]] = []
                while index < lines.count, let itemText = parseBulletItem(lines[index]) {
                    items.append(parseInline(itemText))
                    index += 1
                }
                blocks.append(.bulletList(items: items))
                continue
            }

            // Ordered list (1. ...).
            if let first = parseOrderedItem(line) {
                var items: [[MarkdownInline]] = [parseInline(first.text)]
                index += 1
                while index < lines.count, let next = parseOrderedItem(lines[index]) {
                    items.append(parseInline(next.text))
                    index += 1
                }
                blocks.append(.orderedList(start: first.number, items: items))
                continue
            }

            // Paragraph until blank line or block starter.
            var paragraphLines: [String] = [line]
            index += 1
            while index < lines.count {
                let next = lines[index]
                let nextTrim = next.trimmingCharacters(in: .whitespaces)
                if nextTrim.isEmpty
                    || parseFenceOpen(nextTrim) != nil
                    || parseHeading(nextTrim) != nil
                    || isThematicBreak(nextTrim)
                    || nextTrim.hasPrefix(">")
                    || parseBulletItem(next) != nil
                    || parseOrderedItem(next) != nil
                {
                    break
                }
                paragraphLines.append(next)
                index += 1
            }
            let joined = paragraphLines.joined(separator: "\n")
            blocks.append(.paragraph(spans: parseInline(joined)))
        }

        return blocks
    }

    public static func parseInline(_ input: String) -> [MarkdownInline] {
        var result: [MarkdownInline] = []
        var buffer = ""
        let chars = Array(input)
        var i = 0

        func flushBuffer() {
            if !buffer.isEmpty {
                result.append(.text(buffer))
                buffer = ""
            }
        }

        while i < chars.count {
            let ch = chars[i]

            // Backslash escape for ASCII punctuation.
            if ch == "\\" && i + 1 < chars.count && isEscapablePunctuation(chars[i + 1]) {
                buffer.append(chars[i + 1])
                i += 2
                continue
            }

            // Inline code span (`...` or ``...``).
            if ch == "`" {
                let tickCount = countRun(of: "`", in: chars, from: i)
                if let closeIndex = findClosingRun(of: "`", count: tickCount, in: chars, from: i + tickCount) {
                    flushBuffer()
                    var content = String(chars[(i + tickCount)..<closeIndex])
                    if content.count >= 2 && content.hasPrefix(" ") && content.hasSuffix(" ")
                        && !content.allSatisfy({ $0 == " " })
                    {
                        content.removeFirst()
                        content.removeLast()
                    }
                    result.append(.code(content))
                    i = closeIndex + tickCount
                    continue
                }
            }

            // Link [label](url) — allow only http, https, mailto.
            if ch == "[", let parsedLink = parseLink(in: chars, from: i) {
                if isSafeLinkURL(parsedLink.url) {
                    flushBuffer()
                    result.append(.link(label: parsedLink.label, url: parsedLink.url))
                    i = parsedLink.nextIndex
                    continue
                }
            }

            // Strikethrough ~~...~~.
            if ch == "~" && i + 1 < chars.count && chars[i + 1] == "~" {
                if let closeIndex = findClosingPair("~", in: chars, from: i + 2) {
                    flushBuffer()
                    let inner = String(chars[(i + 2)..<closeIndex])
                    result.append(.strikethrough(parseInline(inner)))
                    i = closeIndex + 2
                    continue
                }
            }

            // Strong **...** or __...__.
            if (ch == "*" || ch == "_") && i + 1 < chars.count && chars[i + 1] == ch {
                if canOpenDelimiter(ch, in: chars, at: i),
                   let closeIndex = findClosingPair(ch, in: chars, from: i + 2),
                   closeIndex > i + 2
                {
                    flushBuffer()
                    let inner = String(chars[(i + 2)..<closeIndex])
                    result.append(.strong(parseInline(inner)))
                    i = closeIndex + 2
                    continue
                }
            }

            // Emphasis *...* or _..._.
            if ch == "*" || ch == "_" {
                if canOpenDelimiter(ch, in: chars, at: i),
                   let closeIndex = findClosingSingle(ch, in: chars, from: i + 1),
                   closeIndex > i + 1
                {
                    flushBuffer()
                    let inner = String(chars[(i + 1)..<closeIndex])
                    result.append(.emphasis(parseInline(inner)))
                    i = closeIndex + 1
                    continue
                }
            }

            buffer.append(ch)
            i += 1
        }

        flushBuffer()
        return result
    }

    // MARK: - Block helpers

    private static func parseFenceOpen(_ trimmed: String) -> (char: Character, count: Int, language: String?)? {
        guard let first = trimmed.first, first == "`" || first == "~" else { return nil }
        var count = 0
        for ch in trimmed {
            if ch == first { count += 1 } else { break }
        }
        guard count >= 3 else { return nil }
        let rest = String(trimmed.dropFirst(count)).trimmingCharacters(in: .whitespaces)
        if first == "`" && rest.contains("`") { return nil }
        let lang = rest.split(whereSeparator: { $0.isWhitespace }).first.map(String.init)
        return (first, count, lang?.isEmpty == true ? nil : lang)
    }

    private static func isFenceClose(_ line: String, char: Character, minCount: Int) -> Bool {
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else { return false }
        var count = 0
        for ch in trimmed {
            if ch == char { count += 1 } else { return false }
        }
        return count >= minCount
    }

    private static func parseHeading(_ trimmed: String) -> (level: Int, text: String)? {
        var level = 0
        for ch in trimmed {
            if ch == "#" { level += 1 } else { break }
        }
        guard (1...6).contains(level) else { return nil }
        let afterHashes = trimmed.dropFirst(level)
        guard afterHashes.isEmpty || afterHashes.first == " " || afterHashes.first == "\t" else {
            return nil
        }
        let text = afterHashes.trimmingCharacters(in: .whitespaces)
        return (level, text)
    }

    private static func isThematicBreak(_ trimmed: String) -> Bool {
        let stripped = trimmed.filter { !$0.isWhitespace }
        guard stripped.count >= 3, let first = stripped.first else { return false }
        guard first == "-" || first == "*" || first == "_" else { return false }
        return stripped.allSatisfy { $0 == first }
    }

    private static func parseBulletItem(_ line: String) -> String? {
        let trimmed = line.drop(while: { $0 == " " || $0 == "\t" })
        guard let first = trimmed.first, first == "-" || first == "*" || first == "+" else {
            return nil
        }
        let rest = trimmed.dropFirst()
        guard rest.first == " " || rest.first == "\t" else { return nil }
        return rest.trimmingCharacters(in: .whitespaces)
    }

    private static func parseOrderedItem(_ line: String) -> (number: Int, text: String)? {
        let trimmed = line.drop(while: { $0 == " " || $0 == "\t" })
        var digits = ""
        var idx = trimmed.startIndex
        while idx < trimmed.endIndex, trimmed[idx].isASCII && trimmed[idx].isNumber {
            digits.append(trimmed[idx])
            idx = trimmed.index(after: idx)
        }
        guard !digits.isEmpty, digits.count <= 9, let num = Int(digits) else { return nil }
        guard idx < trimmed.endIndex, trimmed[idx] == "." || trimmed[idx] == ")" else { return nil }
        idx = trimmed.index(after: idx)
        guard idx < trimmed.endIndex, trimmed[idx] == " " || trimmed[idx] == "\t" else { return nil }
        let text = trimmed[trimmed.index(after: idx)...].trimmingCharacters(in: .whitespaces)
        return (num, text)
    }

    // MARK: - Inline helpers

    private static func isEscapablePunctuation(_ ch: Character) -> Bool {
        "\\`*_{}[]()#+-.!~>".contains(ch)
    }

    private static func countRun(of target: Character, in chars: [Character], from start: Int) -> Int {
        var count = 0
        while start + count < chars.count && chars[start + count] == target {
            count += 1
        }
        return count
    }

    private static func findClosingRun(
        of target: Character,
        count: Int,
        in chars: [Character],
        from start: Int
    ) -> Int? {
        var i = start
        while i < chars.count {
            if chars[i] == target {
                let run = countRun(of: target, in: chars, from: i)
                if run == count {
                    return i
                }
                i += run
                continue
            }
            i += 1
        }
        return nil
    }

    private static func canOpenDelimiter(_ ch: Character, in chars: [Character], at index: Int) -> Bool {
        if ch == "_" && index > 0 && isWordChar(chars[index - 1]) {
            return false
        }
        return true
    }

    private static func findClosingPair(_ ch: Character, in chars: [Character], from start: Int) -> Int? {
        var i = start
        while i + 1 < chars.count {
            if chars[i] == "\\" {
                i += 2
                continue
            }
            if chars[i] == ch && chars[i + 1] == ch {
                if ch == "_" && i + 2 < chars.count && isWordChar(chars[i + 2]) {
                    i += 1
                    continue
                }
                return i
            }
            i += 1
        }
        return nil
    }

    private static func findClosingSingle(_ ch: Character, in chars: [Character], from start: Int) -> Int? {
        var i = start
        while i < chars.count {
            if chars[i] == "\\" {
                i += 2
                continue
            }
            if chars[i] == ch {
                if ch == "_" && i + 1 < chars.count && isWordChar(chars[i + 1]) {
                    i += 1
                    continue
                }
                if i + 1 < chars.count && chars[i + 1] == ch {
                    i += 2
                    continue
                }
                return i
            }
            i += 1
        }
        return nil
    }

    private static func isWordChar(_ ch: Character) -> Bool {
        ch.isLetter || ch.isNumber
    }

    private static func parseLink(
        in chars: [Character],
        from start: Int
    ) -> (label: String, url: String, nextIndex: Int)? {
        guard start < chars.count, chars[start] == "[" else { return nil }
        var i = start + 1
        while i < chars.count && chars[i] != "]" {
            if chars[i] == "\n" { return nil }
            i += 1
        }
        guard i + 1 < chars.count, chars[i] == "]", chars[i + 1] == "(" else { return nil }
        let label = String(chars[(start + 1)..<i])
        var j = i + 2
        var parenDepth = 0
        while j < chars.count {
            let c = chars[j]
            if c == "(" {
                parenDepth += 1
            } else if c == ")" {
                if parenDepth == 0 {
                    let url = String(chars[(i + 2)..<j]).trimmingCharacters(in: .whitespaces)
                    return (label, url, j + 1)
                }
                parenDepth -= 1
            } else if c == "\n" {
                return nil
            }
            j += 1
        }
        return nil
    }

    public static func isSafeLinkURL(_ raw: String) -> Bool {
        guard !raw.isEmpty,
              let url = URL(string: raw),
              let scheme = url.scheme?.lowercased(),
              allowedLinkSchemes.contains(scheme)
        else {
            return false
        }
        return true
    }
}
