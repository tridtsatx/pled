import Foundation
import CryptoKit

struct CachedSessionTranscript: Codable {
    struct CachedMeta: Codable {
        let id: String
        let name: String?
        let title: String
        let cwd: String
        let gitBranch: String?
        let gitDirty: Bool?
        let createdAtMs: UInt64
        let updatedAtMs: UInt64
        let provider: String
        let model: String
        let effort: String
        let mode: String
        let firstPrompt: String?
        let pinned: Bool
        let parentSession: String?
        let branchedFromSeq: UInt64?
        let status: String

        init(_ meta: RcSessionMeta) {
            self.id = meta.id
            self.name = meta.name
            self.title = meta.title
            self.cwd = meta.cwd
            self.gitBranch = meta.gitBranch
            self.gitDirty = meta.gitDirty
            self.createdAtMs = meta.createdAtMs
            self.updatedAtMs = meta.updatedAtMs
            self.provider = meta.provider
            self.model = meta.model
            self.effort = meta.effort
            self.mode = meta.mode
            self.firstPrompt = meta.firstPrompt
            self.pinned = meta.pinned
            self.parentSession = meta.parentSession
            self.branchedFromSeq = meta.branchedFromSeq
            self.status = meta.status
        }

        func toRc() -> RcSessionMeta {
            RcSessionMeta(
                id: id,
                name: name,
                title: title,
                cwd: cwd,
                gitBranch: gitBranch,
                gitDirty: gitDirty,
                createdAtMs: createdAtMs,
                updatedAtMs: updatedAtMs,
                provider: provider,
                model: model,
                effort: effort,
                mode: mode,
                firstPrompt: firstPrompt,
                pinned: pinned,
                parentSession: parentSession,
                branchedFromSeq: branchedFromSeq,
                status: status
            )
        }
    }

    struct CachedItem: Codable {
        let seq: UInt64
        let agent: String
        let tsMs: UInt64
        let kind: String
        let text: String
        let complete: Bool
        let callId: String?
        let toolName: String?
        let title: String?
        let status: String?
        let durationMs: UInt64?
        let exitCode: Int32?
        let truncated: Bool

        init(_ item: RcTranscriptItem, maxChars: Int) {
            let cappedText = item.text.count > maxChars ? String(item.text.prefix(maxChars)) : item.text
            self.seq = item.seq
            self.agent = item.agent
            self.tsMs = item.tsMs
            self.kind = item.kind
            self.text = cappedText
            self.complete = item.complete
            self.callId = item.callId
            self.toolName = item.toolName
            self.title = item.title
            self.status = item.status
            self.durationMs = item.durationMs
            self.exitCode = item.exitCode
            self.truncated = item.truncated || item.text.count > maxChars
        }

        func toRc() -> RcTranscriptItem {
            RcTranscriptItem(
                seq: seq,
                agent: agent,
                tsMs: tsMs,
                kind: kind,
                text: text,
                complete: complete,
                callId: callId,
                toolName: toolName,
                title: title,
                status: status,
                durationMs: durationMs,
                exitCode: exitCode,
                truncated: truncated,
                json: ""
            )
        }
    }

    let hostName: String
    let sessionID: String
    let savedAtMs: UInt64
    let hasMoreHistory: Bool
    let meta: CachedMeta?
    let items: [CachedItem]
}

final class SessionTranscriptCache: @unchecked Sendable {
    static let maxMemorySessions = 12
    static let maxDiskSessions = 24
    static let maxCachedItems = 80
    static let maxItemTextChars = 65_536

    private let lock = NSLock()
    private var memory: [String: CachedSessionTranscript] = [:]
    private var memoryOrder: [String] = []
    private let cacheDir: URL?

    init() {
        let base = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
        let dir = base?.appendingPathComponent("pled-rc-sessions", isDirectory: true)
        if let dir {
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        }
        self.cacheDir = dir
    }

    func load(hostName: String, sessionID: String) -> CachedSessionTranscript? {
        let key = "\(hostName)\0\(sessionID)"
        lock.lock()
        if let hit = memory[key] {
            touchMemoryLocked(key)
            lock.unlock()
            return hit
        }
        lock.unlock()

        guard let url = fileURL(hostName: hostName, sessionID: sessionID),
              let data = try? Data(contentsOf: url),
              let decoded = try? JSONDecoder().decode(CachedSessionTranscript.self, from: data),
              decoded.hostName == hostName,
              decoded.sessionID == sessionID
        else {
            return nil
        }
        lock.lock()
        memory[key] = decoded
        touchMemoryLocked(key)
        lock.unlock()
        return decoded
    }

    func save(
        hostName: String,
        sessionID: String,
        meta: RcSessionMeta?,
        items: [RcTranscriptItem],
        hasMoreHistory: Bool
    ) {
        let sorted = items.sorted { $0.seq < $1.seq }
        let trimmed = max(0, sorted.count - Self.maxCachedItems)
        let tail = trimmed > 0 ? Array(sorted.suffix(Self.maxCachedItems)) : sorted
        let entry = CachedSessionTranscript(
            hostName: hostName,
            sessionID: sessionID,
            savedAtMs: UInt64(Date().timeIntervalSince1970 * 1000),
            hasMoreHistory: hasMoreHistory || trimmed > 0,
            meta: meta.map(CachedSessionTranscript.CachedMeta.init),
            items: tail.map { CachedSessionTranscript.CachedItem($0, maxChars: Self.maxItemTextChars) }
        )
        let key = "\(hostName)\0\(sessionID)"
        lock.lock()
        memory[key] = entry
        touchMemoryLocked(key)
        lock.unlock()

        guard let url = fileURL(hostName: hostName, sessionID: sessionID),
              let data = try? JSONEncoder().encode(entry)
        else {
            return
        }
        try? data.write(to: url, options: .atomic)
        pruneDisk()
    }

    func removeSession(hostName: String, sessionID: String) {
        let key = "\(hostName)\0\(sessionID)"
        lock.lock()
        memory.removeValue(forKey: key)
        memoryOrder.removeAll { $0 == key }
        lock.unlock()
        if let url = fileURL(hostName: hostName, sessionID: sessionID) {
            try? FileManager.default.removeItem(at: url)
        }
    }

    func clearHost(_ hostName: String) {
        let prefix = "\(hostName)\0"
        lock.lock()
        memory = memory.filter { !$0.key.hasPrefix(prefix) }
        memoryOrder.removeAll { $0.hasPrefix(prefix) }
        lock.unlock()
        guard let dir = cacheDir else { return }
        let hostPrefix = "\(Self.sha256Prefix(hostName, len: 16))_"
        if let urls = try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) {
            for url in urls where url.lastPathComponent.hasPrefix(hostPrefix) {
                try? FileManager.default.removeItem(at: url)
            }
        }
    }

    private func touchMemoryLocked(_ key: String) {
        memoryOrder.removeAll { $0 == key }
        memoryOrder.append(key)
        while memoryOrder.count > Self.maxMemorySessions {
            let oldest = memoryOrder.removeFirst()
            memory.removeValue(forKey: oldest)
        }
    }

    private func pruneDisk() {
        guard let dir = cacheDir,
              let urls = try? FileManager.default.contentsOfDirectory(
                  at: dir,
                  includingPropertiesForKeys: [.contentModificationDateKey]
              ),
              urls.count > Self.maxDiskSessions
        else {
            return
        }
        let sorted = urls.sorted { lhs, rhs in
            let lDate = (try? lhs.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            let rDate = (try? rhs.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            return lDate < rDate
        }
        for url in sorted.prefix(urls.count - Self.maxDiskSessions) {
            try? FileManager.default.removeItem(at: url)
        }
    }

    private func fileURL(hostName: String, sessionID: String) -> URL? {
        guard let dir = cacheDir else { return nil }
        let h = Self.sha256Prefix(hostName, len: 16)
        let s = Self.sha256Prefix(sessionID, len: 32)
        return dir.appendingPathComponent("\(h)_\(s).json")
    }

    private static func sha256Prefix(_ value: String, len: Int) -> String {
        let digest = SHA256.hash(data: Data(value.utf8))
        let hex = digest.map { String(format: "%02x", $0) }.joined()
        return String(hex.prefix(len))
    }
}
