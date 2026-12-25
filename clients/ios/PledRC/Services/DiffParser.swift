import Foundation

/// Pure Swift unified-diff line parser for tool call previews and patch outputs.
public enum DiffLineKind: Equatable, Sendable {
    case fileHeader
    case hunkHeader
    case added
    case removed
    case context
    case meta
}

public struct DiffLine: Identifiable, Equatable, Sendable {
    public let id: Int
    public let kind: DiffLineKind
    public let text: String

    public init(id: Int, kind: DiffLineKind, text: String) {
        self.id = id
        self.kind = kind
        self.text = text
    }
}

public struct DiffSummary: Equatable, Sendable {
    public let added: Int
    public let removed: Int

    public init(added: Int, removed: Int) {
        self.added = added
        self.removed = removed
    }
}

public enum DiffParser {
    /// Returns `true` when `text` appears to contain a unified diff rather than plain stdout.
    public static func looksLikeDiff(_ text: String) -> Bool {
        let lines = splitLines(text)
        var sawMinusHeader = false
        var sawPlusHeader = false

        for line in lines {
            if line.hasPrefix("diff --git ") || line.hasPrefix("@@ ") {
                return true
            }
            if line.hasPrefix("--- ") {
                sawMinusHeader = true
            } else if line.hasPrefix("+++ ") {
                sawPlusHeader = true
            }
            if sawMinusHeader && sawPlusHeader {
                return true
            }
        }
        return false
    }

    public static func parse(_ text: String) -> [DiffLine] {
        let lines = splitLines(text)
        var result: [DiffLine] = []
        result.reserveCapacity(lines.count)
        var insideHunk = false

        for (index, line) in lines.enumerated() {
            let kind: DiffLineKind
            if line.hasPrefix("diff --git ")
                || line.hasPrefix("index ")
                || line.hasPrefix("--- ")
                || line.hasPrefix("+++ ")
                || line.hasPrefix("new file mode ")
                || line.hasPrefix("deleted file mode ")
                || line.hasPrefix("similarity index ")
                || line.hasPrefix("rename from ")
                || line.hasPrefix("rename to ")
            {
                kind = .fileHeader
                insideHunk = false
            } else if line.hasPrefix("@@ ") || line == "@@" {
                kind = .hunkHeader
                insideHunk = true
            } else if line.hasPrefix("\\ ") {
                kind = .meta
            } else if line.hasPrefix("+") && !line.hasPrefix("+++") {
                kind = .added
            } else if line.hasPrefix("-") && !line.hasPrefix("---") {
                kind = .removed
            } else if insideHunk || line.hasPrefix(" ") {
                kind = .context
            } else {
                kind = .context
            }
            result.append(DiffLine(id: index, kind: kind, text: line))
        }

        return result
    }

    public static func summarize(_ lines: [DiffLine]) -> DiffSummary {
        var added = 0
        var removed = 0
        for line in lines {
            switch line.kind {
            case .added:
                added += 1
            case .removed:
                removed += 1
            case .fileHeader, .hunkHeader, .context, .meta:
                break
            }
        }
        return DiffSummary(added: added, removed: removed)
    }

    /// Extracts optional `diff: { added, removed }` metadata from a serialized `TranscriptItem.json`.
    public static func decodeDiffStat(fromTranscriptJSON json: String) -> DiffSummary? {
        guard let data = json.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let diff = object["diff"] as? [String: Any],
              let added = (diff["added"] as? NSNumber)?.intValue,
              let removed = (diff["removed"] as? NSNumber)?.intValue
        else {
            return nil
        }
        return DiffSummary(added: max(0, added), removed: max(0, removed))
    }

    private static func splitLines(_ text: String) -> [String] {
        guard !text.isEmpty else { return [] }
        let normalized = text
            .replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
        return normalized.components(separatedBy: "\n")
    }
}
