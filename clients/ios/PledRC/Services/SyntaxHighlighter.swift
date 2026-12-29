import Foundation
import SwiftUI

/// Pure Swift syntax highlighter mirroring Pled Harness token colors.
enum SyntaxHighlighter {
    private static let maxLineChars = 2000
    private static let maxTotalChars = 100_000

    private enum Lang {
        case json, rust, ts, python, bash, yaml, toml, sql, html, css, clike, ruby, http, markdown
    }

    private static let aliases: [String: Lang] = [
        "json": .json, "jsonc": .json, "json5": .json, "jsonl": .json,
        "rs": .rust, "rust": .rust,
        "ts": .ts, "tsx": .ts, "js": .ts, "jsx": .ts, "mjs": .ts, "cjs": .ts,
        "typescript": .ts, "javascript": .ts,
        "py": .python, "python": .python, "python3": .python,
        "sh": .bash, "bash": .bash, "zsh": .bash, "shell": .bash,
        "yaml": .yaml, "yml": .yaml,
        "toml": .toml,
        "sql": .sql, "psql": .sql, "mysql": .sql, "pgsql": .sql,
        "html": .html, "htm": .html, "xml": .html, "svg": .html,
        "css": .css, "scss": .css, "less": .css,
        "swift": .clike, "kt": .clike, "kts": .clike, "kotlin": .clike,
        "java": .clike, "go": .clike, "c": .clike, "h": .clike,
        "cpp": .clike, "cc": .clike, "hpp": .clike, "cs": .clike, "php": .clike,
        "rb": .ruby, "ruby": .ruby,
        "http": .http, "rest": .http,
        "md": .markdown, "markdown": .markdown,
    ]

    private static let jsonKeywords: Set<String> = ["true", "false", "null"]
    private static let httpMethods: Set<String> = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE", "CONNECT"]
    private static let clikeKeywords: Set<String> = [
        "as", "async", "await", "bool", "break", "case", "catch", "class", "const", "continue",
        "def", "default", "do", "else", "enum", "export", "extends", "false", "final", "finally",
        "fn", "for", "from", "fun", "func", "function", "guard", "if", "impl", "import", "in",
        "interface", "is", "let", "match", "mod", "mut", "new", "nil", "null", "override", "package",
        "private", "protected", "pub", "public", "return", "self", "static", "struct", "super",
        "switch", "this", "throw", "true", "try", "type", "val", "var", "void", "when", "where", "while",
    ]
    private static let pythonKeywords: Set<String> = [
        "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "elif", "else",
        "except", "finally", "for", "from", "if", "import", "in", "is", "lambda", "not", "or",
        "pass", "raise", "return", "try", "while", "with", "yield", "True", "False", "None",
    ]
    private static let bashKeywords: Set<String> = [
        "case", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if", "in", "then", "until", "while",
    ]
    private static let sqlKeywords: Set<String> = [
        "ADD", "ALL", "ALTER", "AND", "AS", "BY", "CREATE", "DELETE", "DISTINCT", "DROP", "FROM",
        "GROUP", "HAVING", "IN", "INDEX", "INSERT", "INTO", "IS", "JOIN", "KEY", "LEFT", "LIMIT",
        "NOT", "NULL", "ON", "OR", "ORDER", "PRIMARY", "RIGHT", "SELECT", "SET", "TABLE", "UNION",
        "UPDATE", "VALUES", "WHERE", "WITH",
    ]

    static func highlight(code: String, language: String?) -> AttributedString {
        guard code.count <= maxTotalChars else {
            return plain(code)
        }
        guard let lang = detectLang(hint: language, content: code) else {
            return plain(code)
        }
        var output = AttributedString()
        let lines = code.split(separator: "\n", omittingEmptySubsequences: false)
        var inFenceChar: Character?
        var inFenceLen = 0
        var fenceInner: Lang?
        for (idx, rawLine) in lines.enumerated() {
            let line = String(rawLine)
            if line.count > maxLineChars {
                output += plain(line)
            } else if lang == .markdown {
                output += highlightMarkdownLine(line, fenceChar: &inFenceChar, fenceLen: &inFenceLen, inner: &fenceInner)
            } else {
                output += highlightLine(line, lang: lang)
            }
            if idx < lines.count - 1 {
                output += plain("\n")
            }
        }
        return output
    }

    private static func detectLang(hint: String?, content: String) -> Lang? {
        let token = (hint ?? "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .split(whereSeparator: { $0.isWhitespace || $0 == "," || $0 == "{" })
            .first
            .map { String($0).lowercased() } ?? ""
        if !token.isEmpty && token != "text" && token != "txt" {
            let fileName = token.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? token
            if let dot = fileName.lastIndex(of: ".") {
                let ext = String(fileName[fileName.index(after: dot)...])
                if let lang = aliases[ext] { return lang }
            }
            if let lang = aliases[fileName] { return lang }
        }
        let trimmed = content.trimmingCharacters(in: .whitespacesAndNewlines)
        if (trimmed.hasPrefix("{") || trimmed.hasPrefix("[")) && trimmed.contains("\"") && (trimmed.contains(":") || trimmed.hasPrefix("[")) {
            return .json
        }
        return nil
    }

    private static func plain(_ text: String, color: Color = PledTheme.foreground) -> AttributedString {
        var attr = AttributedString(text)
        attr.foregroundColor = color
        return attr
    }

    private static func highlightMarkdownLine(
        _ line: String,
        fenceChar: inout Character?,
        fenceLen: inout Int,
        inner: inout Lang?
    ) -> AttributedString {
        let trimmed = line.drop(while: { $0 == " " || $0 == "\t" })
        if let fc = fenceChar {
            let run = trimmed.prefix(while: { $0 == fc }).count
            if run >= fenceLen && trimmed.dropFirst(run).allSatisfy(\.isWhitespace) {
                fenceChar = nil
                fenceLen = 0
                inner = nil
                return plain(line, color: PledTheme.dim)
            }
            if let innerLang = inner {
                return highlightLine(line, lang: innerLang)
            }
            return plain(line)
        }
        if let first = trimmed.first, first == "`" || first == "~" {
            let run = trimmed.prefix(while: { $0 == first }).count
            let after = String(trimmed.dropFirst(run))
            if run >= 3 && (first == "~" || !after.contains("`")) {
                fenceChar = first
                fenceLen = run
                let info = after.trimmingCharacters(in: .whitespaces)
                inner = info.isEmpty ? nil : detectLang(hint: info, content: "")
                var out = plain(String(repeating: first, count: run), color: PledTheme.dim)
                if !after.isEmpty { out += plain(after, color: PledTheme.cyan) }
                return out
            }
        }
        if trimmed.hasPrefix("#") {
            let hashes = trimmed.prefix(while: { $0 == "#" }).count
            if (1...6).contains(hashes) && trimmed.dropFirst(hashes).first == " " {
                return plain(String(trimmed.prefix(hashes)), color: PledTheme.violet)
                    + plain(String(trimmed.dropFirst(hashes)), color: PledTheme.cyan)
            }
        }
        return plain(line)
    }

    private static func highlightLine(_ line: String, lang: Lang) -> AttributedString {
        switch lang {
        case .json: return lexJson(line)
        case .http: return lexHttp(line)
        case .yaml: return lexKeyValue(line, keywords: ["true", "false", "null", "yes", "no", "on", "off"], comment: "#")
        case .toml: return lexToml(line)
        case .bash: return lexWords(line, keywords: bashKeywords, commentPrefix: "#", flags: true)
        case .python: return lexWords(line, keywords: pythonKeywords, commentPrefix: "#", flags: false)
        case .sql: return lexWords(line, keywords: sqlKeywords, commentPrefix: "--", flags: false, upperCase: true)
        default: return lexWords(line, keywords: clikeKeywords, commentPrefix: "//", flags: false)
        }
    }

    private static func lexJson(_ line: String) -> AttributedString {
        var out = AttributedString()
        let chars = Array(line)
        var i = 0
        while i < chars.count {
            let ch = chars[i]
            if ch.isWhitespace {
                out += plain(String(ch)); i += 1
            } else if ch == "\"" {
                var j = i + 1
                while j < chars.count {
                    if chars[j] == "\\" { j += 2; continue }
                    if chars[j] == "\"" { j += 1; break }
                    j += 1
                }
                let end = min(j, chars.count)
                let slice = String(chars[i..<end])
                let rest = String(chars[end...]).trimmingCharacters(in: .whitespaces)
                out += plain(slice, color: rest.hasPrefix(":") ? PledTheme.cyan : PledTheme.green)
                i = end
            } else if ch.isNumber || (ch == "-" && i + 1 < chars.count && chars[i + 1].isNumber) {
                var j = i + 1
                while j < chars.count && (chars[j].isNumber || ".eE+-".contains(chars[j])) { j += 1 }
                out += plain(String(chars[i..<j]), color: PledTheme.yellow)
                i = j
            } else if ch.isLetter {
                var j = i + 1
                while j < chars.count && (chars[j].isLetter || chars[j] == "_") { j += 1 }
                let word = String(chars[i..<j])
                out += plain(word, color: jsonKeywords.contains(word) ? PledTheme.violet : PledTheme.foreground)
                i = j
            } else if "{}[]:,".contains(ch) {
                out += plain(String(ch), color: PledTheme.dim); i += 1
            } else {
                out += plain(String(ch)); i += 1
            }
        }
        return out
    }

    private static func lexHttp(_ line: String) -> AttributedString {
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        if trimmed.hasPrefix("#") || trimmed.hasPrefix("//") {
            return plain(line, color: PledTheme.dim)
        }
        if let firstSpace = line.firstIndex(of: " ") {
            let head = String(line[..<firstSpace])
            if httpMethods.contains(head) {
                let tail = String(line[firstSpace...])
                return plain(head, color: PledTheme.violet) + highlightHttpTarget(tail)
            }
        }
        if let colon = line.firstIndex(of: ":") {
            let name = String(line[..<colon])
            if !name.isEmpty && name.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") }) {
                return plain(name, color: PledTheme.strong)
                    + plain(":", color: PledTheme.dim)
                    + plain(String(line[line.index(after: colon)...]))
            }
        }
        return lexJson(line)
    }

    private static func highlightHttpTarget(_ text: String) -> AttributedString {
        var out = AttributedString()
        var i = text.startIndex
        while let open = text[i...].firstIndex(of: "{") {
            if open > i { out += plain(String(text[i..<open])) }
            if let close = text[open...].firstIndex(of: "}") {
                let after = text.index(after: close)
                out += plain(String(text[open..<after]), color: PledTheme.cyan)
                i = after
            } else {
                out += plain(String(text[open...]))
                return out
            }
        }
        if i < text.endIndex { out += plain(String(text[i...])) }
        return out
    }

    private static func lexToml(_ line: String) -> AttributedString {
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        if trimmed.hasPrefix("[") && trimmed.hasSuffix("]") {
            return plain(line, color: PledTheme.cyan)
        }
        return lexKeyValue(line, keywords: ["true", "false"], comment: "#")
    }

    private static func lexKeyValue(_ line: String, keywords: Set<String>, comment: String) -> AttributedString {
        if line.trimmingCharacters(in: .whitespaces).hasPrefix(comment) {
            return plain(line, color: PledTheme.dim)
        }
        return lexWords(line, keywords: keywords, commentPrefix: comment, flags: false)
    }

    private static func lexWords(
        _ line: String,
        keywords: Set<String>,
        commentPrefix: String,
        flags: Bool,
        upperCase: Bool = false
    ) -> AttributedString {
        var out = AttributedString()
        let chars = Array(line)
        var i = 0
        while i < chars.count {
            let ch = chars[i]
            if commentPrefix.count == 1 && String(ch) == commentPrefix {
                out += plain(String(chars[i...]), color: PledTheme.dim)
                break
            }
            if commentPrefix.count == 2 && i + 1 < chars.count && String([ch, chars[i + 1]]) == commentPrefix {
                out += plain(String(chars[i...]), color: PledTheme.dim)
                break
            }
            if ch == "\"" || ch == "'" {
                var j = i + 1
                while j < chars.count {
                    if chars[j] == "\\" { j += 2; continue }
                    if chars[j] == ch { j += 1; break }
                    j += 1
                }
                let end = min(j, chars.count)
                out += plain(String(chars[i..<end]), color: PledTheme.green)
                i = end
            } else if ch == "$" && flags {
                var j = i + 1
                while j < chars.count && (chars[j].isLetter || chars[j].isNumber || chars[j] == "_" || chars[j] == "{" || chars[j] == "}") { j += 1 }
                out += plain(String(chars[i..<j]), color: PledTheme.cyan)
                i = j
            } else if flags && ch == "-" && i + 1 < chars.count && (chars[i + 1].isLetter || chars[i + 1] == "-") {
                var j = i + 1
                while j < chars.count && !chars[j].isWhitespace { j += 1 }
                out += plain(String(chars[i..<j]), color: PledTheme.violet)
                i = j
            } else if ch.isNumber {
                var j = i + 1
                while j < chars.count && (chars[j].isNumber || chars[j] == "." || chars[j] == "_") { j += 1 }
                out += plain(String(chars[i..<j]), color: PledTheme.yellow)
                i = j
            } else if ch.isLetter || ch == "_" {
                var j = i + 1
                while j < chars.count && (chars[j].isLetter || chars[j].isNumber || chars[j] == "_") { j += 1 }
                let word = String(chars[i..<j])
                let cmp = upperCase ? word.uppercased() : word
                if keywords.contains(cmp) {
                    out += plain(word, color: PledTheme.violet)
                } else if j < chars.count && chars[j] == "(" {
                    out += plain(word, color: PledTheme.strong)
                } else if word.first?.isUppercase == true && !upperCase {
                    out += plain(word, color: PledTheme.cyan)
                } else {
                    out += plain(word)
                }
                i = j
            } else {
                out += plain(String(ch))
                i += 1
            }
        }
        return out
    }
}
