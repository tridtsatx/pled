import Foundation
import SwiftUI

#if canImport(UIKit)
import UIKit
#endif

/// Dedicated background queue for synchronous UniFFI calls that call `tokio::runtime::Runtime::block_on`.
/// Using a GCD queue avoids starving Swift's cooperative thread pool during network I/O or handshakes.
private final class EngineWorkQueue: @unchecked Sendable {
    let queue = DispatchQueue(
        label: "app.pled.rc.engine",
        qos: .userInitiated,
        attributes: .concurrent
    )

    func run<T: Sendable>(_ operation: @escaping @Sendable () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            queue.async {
                do {
                    continuation.resume(returning: try operation())
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }
}

private enum EngineEvent: Sendable {
    case connectionState(RcConnectionState)
    case sessionsChanged([RcSessionMeta])
    case sessionStatus(sessionID: String, status: String)
    case transcriptUpdate([RcTranscriptItem])
    case permissionRequest(RcPermissionRequest)
    case questionRequest(RcQuestionRequest)
    case taskUpdate(RcTaskInfo)
    case modelsUpdated([RcModelInfo])
    case authUpdated(RcAuthInfo)
    case error(String)
}

private final class EventListenerBridge: RcEventListener {
    private let emit: @Sendable (EngineEvent) -> Void

    init(emit: @escaping @Sendable (EngineEvent) -> Void) {
        self.emit = emit
    }

    func onConnectionState(state: RcConnectionState) {
        emit(.connectionState(state))
    }

    func onSessionsChanged(sessions: [RcSessionMeta]) {
        emit(.sessionsChanged(sessions))
    }

    func onSessionStatus(sessionId: String, status: String) {
        emit(.sessionStatus(sessionID: sessionId, status: status))
    }

    func onTranscriptUpdate(items: [RcTranscriptItem]) {
        emit(.transcriptUpdate(items))
    }

    func onPermissionRequest(request: RcPermissionRequest) {
        emit(.permissionRequest(request))
    }

    func onQuestionRequest(request: RcQuestionRequest) {
        emit(.questionRequest(request))
    }

    func onTaskUpdate(task: RcTaskInfo) {
        emit(.taskUpdate(task))
    }

    func onModelsUpdated(models: [RcModelInfo]) {
        emit(.modelsUpdated(models))
    }

    func onAuthUpdated(auth: RcAuthInfo) {
        emit(.authUpdated(auth))
    }

    func onError(message: String) {
        emit(.error(message))
    }
}

public extension RcError {
    var displayMessage: String {
        switch self {
        case let .InvalidArgument(reason):
            return reason
        case .NotConnected:
            return "Not connected to a host."
        case let .NotPaired(host):
            return "Host '\(host)' is not paired."
        case let .Vault(reason):
            return "Keychain error: \(reason)"
        case let .Daemon(reason):
            return "Daemon error: \(reason)"
        case let .Remote(reason):
            return "Connection error: \(reason)"
        case let .Io(reason):
            return "I/O error: \(reason)"
        case let .Protocol(reason):
            return "Protocol error: \(reason)"
        case let .Unexpected(reason):
            return "Unexpected error: \(reason)"
        }
    }
}

public extension RcHostInfo {
    var displayName: String {
        let lower = name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let isGeneric = lower == "default" || lower.hasPrefix("default-")
        if isGeneric, let machine = machineName?.trimmingCharacters(in: .whitespacesAndNewlines), !machine.isEmpty {
            return machine
        }
        return name
    }

    var secondaryMachineLabel: String? {
        guard let machine = machineName?.trimmingCharacters(in: .whitespacesAndNewlines), !machine.isEmpty else {
            return nil
        }
        return machine == displayName ? nil : machine
    }
}

public extension RcConnectionState {
    var isConnected: Bool {
        if case .connected = self { return true }
        return false
    }

    var isTransitioning: Bool {
        switch self {
        case .connecting, .reconnecting:
            return true
        case .disconnected, .connected:
            return false
        }
    }

    var hostName: String? {
        switch self {
        case .disconnected:
            return nil
        case let .connecting(hostName),
             let .connected(hostName, _, _),
             let .reconnecting(hostName, _):
            return hostName
        }
    }

    var machineName: String? {
        if case let .connected(_, machineName, _) = self {
            return machineName
        }
        return nil
    }

    var displayHostName: String? {
        guard let hostName else { return nil }
        let lower = hostName.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let isGeneric = lower == "default" || lower.hasPrefix("default-")
        if isGeneric, let machine = machineName?.trimmingCharacters(in: .whitespacesAndNewlines), !machine.isEmpty {
            return machine
        }
        return hostName
    }

    var statusLabel: String {
        switch self {
        case let .disconnected(reason):
            if let reason, !reason.isEmpty {
                return "Disconnected: \(reason)"
            }
            return "Disconnected"
        case let .connecting(hostName):
            return "Connecting to \(hostName)..."
        case let .connected(_, _, daemonVersion):
            let name = displayHostName ?? hostName ?? "host"
            return "Connected to \(name) (v\(daemonVersion))"
        case let .reconnecting(hostName, attempt):
            return "Reconnecting to \(hostName) (#\(attempt))..."
        }
    }
}

public enum RcConstants {
    public static let maxUploadBytes: Int = 50 * 1024 * 1024
    public static let maxInlineImageBytes: Int = 4 * 1024 * 1024
    public static let supportedModes: [String] = ["build", "auto", "plan", "bypass"]
    public static let defaultEfforts: [String] = ["low", "medium", "high"]
    public static let initialHistoryChunk: UInt32 = 40
    public static let olderHistoryChunk: UInt32 = 40
}

@MainActor
public final class RcStore: ObservableObject {
    @Published public private(set) var hosts: [RcHostInfo] = []
    @Published public private(set) var connectionState: RcConnectionState = .disconnected(reason: nil)
    @Published public private(set) var activeHostName: String?
    @Published public private(set) var sessions: [RcSessionMeta] = []
    @Published public private(set) var sessionStatuses: [String: String] = [:]
    @Published public private(set) var openingSessionID: String?
    @Published public var searchQuery: String = ""
    @Published public private(set) var activeSnapshot: RcSnapshot?
    @Published public private(set) var activeSession: RcSessionMeta?
    @Published public private(set) var transcript: [RcTranscriptItem] = []
    @Published public private(set) var hasMoreHistory: Bool = false
    @Published public private(set) var pendingPermissions: [RcPermissionRequest] = []
    @Published public private(set) var pendingQuestions: [RcQuestionRequest] = []
    @Published public private(set) var tasks: [RcTaskInfo] = []
    @Published public private(set) var models: [RcModelInfo] = []
    @Published public private(set) var authProviders: [RcAuthInfo] = []
    @Published public private(set) var turnActive: Bool = false

    @Published public private(set) var queuedAttachments: [RcAttachment] = []
    @Published public private(set) var uploadedFiles: [RcUploadedFile] = []
    @Published public var composerText: String = ""
    @Published public var pendingPairing: PendingPairingConfirmation?
    @Published public var errorBanner: String?

    @Published public private(set) var isBusy: Bool = false
    @Published public private(set) var isUploading: Bool = false
    @Published public private(set) var isLoadingHistory: Bool = false
    @Published public private(set) var isSyncingSession: Bool = false
    @Published public private(set) var isSearchingSessions: Bool = false
    @Published public var selectedSessionID: String?

    public let notifications = NotificationManager()

    private var engine: RcEngine?
    private let workQueue = EngineWorkQueue()
    private let sessionCache = SessionTranscriptCache()
    private var snapshotRefreshTask: Task<Void, Never>?
    private var cacheSaveTask: Task<Void, Never>?
    private var errorDismissTask: Task<Void, Never>?
    private var didAutoConnect: Bool = false

    public var activeHostDisplayName: String? {
        if let active = activeHostName {
            if let info = hosts.first(where: { $0.name == active }) {
                return info.displayName
            }
            if let display = connectionState.displayHostName, connectionState.hostName == active {
                return display
            }
            return active
        }
        return connectionState.displayHostName
    }

    public init() {
        self.engine = nil
        self.errorBanner = nil

        let vault = KeychainVault()
        do {
            let stateDir = try Self.ensureStateDirectory()
            let bridge = EventListenerBridge { [weak self] event in
                Task { @MainActor [weak self] in
                    self?.handleEvent(event)
                }
            }
            self.engine = try RcEngine(
                stateDir: stateDir.path,
                vault: vault,
                listener: bridge
            )
        } catch let error as RcError {
            self.errorBanner = error.displayMessage
        } catch {
            self.errorBanner = error.localizedDescription
        }

        if self.engine != nil {
            Task {
                await self.loadHosts()
                await self.autoConnectIfNeeded()
                await self.notifications.requestAuthorizationIfNeeded()
            }
        }
    }

    private func autoConnectIfNeeded() async {
        guard !didAutoConnect, pendingPairing == nil, activeHostName == nil, !hosts.isEmpty else {
            return
        }
        let defaults = UserDefaults.standard
        let autoConnect = defaults.object(forKey: AppSettingsStore.Keys.autoConnectLastHost) as? Bool
            ?? AppSettingsStore.Defaults.autoConnectLastHost
        guard autoConnect else { return }
        didAutoConnect = true
        let lastHost = defaults.string(forKey: AppSettingsStore.Keys.lastActiveHostName)
        let target = hosts.first(where: { $0.name == lastHost }) ?? hosts.first
        if let target {
            await connectHost(target.name)
        }
    }

    public var defaultDeviceName: String {
        #if canImport(UIKit)
        let name = UIDevice.current.name.trimmingCharacters(in: .whitespacesAndNewlines)
        return name.isEmpty ? "iPhone" : String(name.prefix(48))
        #else
        return "iPhone"
        #endif
    }

    public var availableCwds: [String] {
        var seen = Set<String>()
        var result: [String] = []
        for session in sessions {
            if !session.cwd.isEmpty && seen.insert(session.cwd).inserted {
                result.append(session.cwd)
            }
        }
        return result
    }

    public var activeModelInfo: RcModelInfo? {
        guard let meta = activeSession else { return nil }
        return models.first { $0.provider == meta.provider && $0.model == meta.model }
    }

    public var availableEfforts: [String] {
        let supported = activeModelInfo?.supportedEfforts ?? []
        return supported.isEmpty ? RcConstants.defaultEfforts : supported
    }

    public func updateScenePhase(_ phase: ScenePhase) {
        let isActive = (phase == .active)
        notifications.isAppActive = isActive
        if isActive, let engine, activeHostName != nil, case .disconnected = connectionState {
            return
        } else if !isActive {
            flushActiveSessionCache()
        } else if isActive, let engine, activeHostName != nil {
            Task {
                if let healthy = try? await workQueue.run({ try engine.checkConnection() }), healthy {
                    await loadSessions()
                    if activeSession != nil {
                        await refreshSnapshot()
                    }
                }
            }
        }
    }

    public func dismissError() {
        errorDismissTask?.cancel()
        errorDismissTask = nil
        errorBanner = nil
    }

    public func showError(_ message: String) {
        errorDismissTask?.cancel()
        errorBanner = message
        errorDismissTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 1_800_000_000)
            guard !Task.isCancelled else { return }
            if self?.errorBanner == message {
                self?.errorBanner = nil
            }
        }
    }

    public func handleIncomingURL(_ url: URL) {
        do {
            pendingPairing = try DeepLinkHandler.parse(url)
        } catch {
            showError(error.localizedDescription)
        }
    }

    public func clearPendingPairing() {
        pendingPairing = nil
    }

    // MARK: - Host Management

    public func loadHosts() async {
        guard let engine else { return }
        do {
            let loaded = try await workQueue.run {
                try engine.listHosts()
            }
            hosts = loaded.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        } catch {
            reportError(error)
        }
    }

    @discardableResult
    public func pairHost(
        code: String,
        deviceName: String,
        label: String?
    ) async -> Bool {
        guard let engine else {
            showError("Remote engine is unavailable.")
            return false
        }
        let trimmedLabel = label?.trimmingCharacters(in: .whitespacesAndNewlines)
        let normalizedLabel = (trimmedLabel?.isEmpty == true) ? nil : trimmedLabel
        let normalizedDevice = deviceName.trimmingCharacters(in: .whitespacesAndNewlines)

        isBusy = true
        defer { isBusy = false }

        do {
            let host = try await workQueue.run {
                try engine.pairHost(
                    code: code,
                    deviceName: normalizedDevice,
                    label: normalizedLabel
                )
            }
            activeHostName = host.name
            UserDefaults.standard.set(host.name, forKey: AppSettingsStore.Keys.lastActiveHostName)
            pendingPairing = nil
            await loadHosts()
            await loadPostConnectData()
            return true
        } catch {
            reportError(error)
            return false
        }
    }

    public func connectHost(_ hostName: String) async {
        guard let engine else { return }
        isBusy = true
        defer { isBusy = false }

        do {
            let host = try await workQueue.run {
                try engine.connectHost(hostName: hostName)
            }
            activeHostName = host.name
            UserDefaults.standard.set(host.name, forKey: AppSettingsStore.Keys.lastActiveHostName)
            await loadHosts()
            await loadPostConnectData()
        } catch {
            reportError(error)
        }
    }

    public func disconnect() async {
        guard let engine else { return }
        isBusy = true
        defer { isBusy = false }

        do {
            flushActiveSessionCache()
            try await workQueue.run {
                try engine.disconnect()
            }
            resetActiveSessionState()
            activeHostName = nil
            sessions = []
            models = []
            authProviders = []
        } catch {
            reportError(error)
        }
    }

    public func removeHost(_ hostName: String) async {
        guard let engine else { return }
        isBusy = true
        defer { isBusy = false }

        do {
            try await workQueue.run {
                try engine.removeHost(hostName: hostName)
            }
            if activeHostName == hostName {
                resetActiveSessionState()
                activeHostName = nil
                UserDefaults.standard.removeObject(forKey: AppSettingsStore.Keys.lastActiveHostName)
                sessions = []
            }
            sessionCache.clearHost(hostName)
            hosts.removeAll { $0.name == hostName }
        } catch {
            reportError(error)
        }
    }

    private func loadPostConnectData() async {
        await loadSessions()
        async let modelsTask: Void = loadModels()
        async let authTask: Void = loadAuth()
        _ = await (modelsTask, authTask)
    }

    // MARK: - Sessions

    public func loadSessions(limit: UInt32 = 100, cwd: String? = nil) async {
        guard let engine else { return }
        do {
            let list = try await workQueue.run {
                try engine.listSessions(limit: limit, cwd: cwd)
            }
            sessions = sortSessions(list)
        } catch {
            reportError(error)
        }
    }

    public func searchSessions(query: String) async {
        guard let engine else { return }
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            await loadSessions()
            return
        }
        isSearchingSessions = true
        defer { isSearchingSessions = false }

        do {
            let hits = try await workQueue.run {
                try engine.searchSessions(query: trimmed)
            }
            sessions = sortSessions(hits)
        } catch {
            reportError(error)
        }
    }

    @discardableResult
    public func quickCreateSession() async -> Bool {
        let activeCwd = activeSession?.cwd.trimmingCharacters(in: .whitespacesAndNewlines)
        let firstCwd = sessions.first?.cwd.trimmingCharacters(in: .whitespacesAndNewlines)
        let cwd = (activeCwd?.isEmpty == false ? activeCwd : nil)
            ?? (firstCwd?.isEmpty == false ? firstCwd : nil)
        guard let cwd else { return false }
        return await createSession(cwd: cwd)
    }

    @discardableResult
    public func createSession(cwd: String) async -> Bool {
        guard let engine else { return false }
        let trimmed = cwd.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            showError("Working directory cannot be empty.")
            return false
        }
        isBusy = true
        defer { isBusy = false }

        do {
            let snap = try await workQueue.run {
                try engine.createSession(cwd: trimmed)
            }
            applySnapshot(snap, resettingComposer: true)
            if let meta = snap.meta {
                upsertSessions([meta])
                selectedSessionID = meta.id
            }
            return true
        } catch {
            reportError(error)
            return false
        }
    }

    @discardableResult
    public func attachSession(id: String) async -> Bool {
        guard let engine else { return false }
        guard openingSessionID != id else { return false }
        if activeSession?.id != id {
            flushActiveSessionCache()
        }
        openingSessionID = id
        selectedSessionID = id

        let host = activeHostName
        let cached = host.flatMap { sessionCache.load(hostName: $0, sessionID: id) }
        var cachedItems: [RcTranscriptItem] = []
        var cachedHasMore = false
        var cachedMaxSeq: UInt64? = nil

        if let cached {
            cachedItems = cached.items.map { $0.toRc() }.sorted { $0.seq < $1.seq }
            cachedHasMore = cached.hasMoreHistory
            cachedMaxSeq = cachedItems.last?.seq
            activeSnapshot = nil
            activeSession = cached.meta?.toRc() ?? sessions.first(where: { $0.id == id })
            transcript = cachedItems
            hasMoreHistory = cachedHasMore
            pendingPermissions = []
            pendingQuestions = []
            tasks = []
            turnActive = false
            isBusy = false
            isSyncingSession = true
        } else {
            if activeSession?.id != id {
                activeSnapshot = nil
                activeSession = sessions.first(where: { $0.id == id })
                transcript = []
                hasMoreHistory = false
                pendingPermissions = []
                pendingQuestions = []
                tasks = []
                turnActive = false
            }
            isBusy = true
            isSyncingSession = true
        }

        defer {
            if openingSessionID == id {
                openingSessionID = nil
                isSyncingSession = false
                isBusy = false
            }
        }

        let afterSeq = cachedMaxSeq
        do {
            let snap = try await workQueue.run {
                try engine.attachSessionWindow(
                    id: id,
                    historyLimit: RcConstants.initialHistoryChunk,
                    afterItemSeq: afterSeq
                )
            }
            guard openingSessionID == id else { return false }
            let reconciled = Self.reconcileTranscript(
                cachedItems: cachedItems,
                cachedHasMore: cachedHasMore,
                snapItems: snap.transcript.sorted { $0.seq < $1.seq },
                snapHasMore: snap.hasMoreHistory
            )
            applySnapshot(
                snap,
                resettingComposer: false,
                transcriptOverride: reconciled.items,
                hasMoreOverride: reconciled.hasMore
            )
            if let meta = snap.meta {
                upsertSessions([meta])
                selectedSessionID = meta.id
            }
            isSyncingSession = false
            saveActiveSessionCache()
            return true
        } catch {
            if openingSessionID == id {
                reportError(error)
            }
            return false
        }
    }

    @discardableResult
    public func cloneSession(
        id: String,
        uptoItemSeq: UInt64? = nil,
        exclusive: Bool = false,
        name: String? = nil,
        attachAfterClone: Bool = true
    ) async -> RcSessionMeta? {
        guard let engine else { return nil }
        isBusy = true
        defer { isBusy = false }

        do {
            let cloned = try await workQueue.run {
                try engine.cloneSession(
                    id: id,
                    uptoItemSeq: uptoItemSeq,
                    exclusive: exclusive,
                    name: name
                )
            }
            upsertSessions([cloned])
            if attachAfterClone {
                let snap = try await workQueue.run {
                    try engine.attachSession(id: cloned.id)
                }
                applySnapshot(snap, resettingComposer: false)
                selectedSessionID = cloned.id
            }
            return cloned
        } catch {
            reportError(error)
            return nil
        }
    }

    /// Branches from a transcript message.
    /// - `exclusive == false`: "Branch from here" (includes `item`).
    /// - `exclusive == true`: "Branch before & edit" (excludes `item`, prefilling composer on user messages).
    public func branchFromItem(_ item: RcTranscriptItem, exclusive: Bool) async {
        guard let sessionID = activeSession?.id else { return }
        let prefill = (exclusive && item.kind == "user") ? item.text : nil
        if let _ = await cloneSession(
            id: sessionID,
            uptoItemSeq: item.seq,
            exclusive: exclusive,
            name: nil,
            attachAfterClone: true
        ) {
            if let prefill {
                composerText = prefill
            }
        }
    }

    public func renameSession(id: String, name: String?) async {
        guard let engine else { return }
        let trimmed = name?.trimmingCharacters(in: .whitespacesAndNewlines)
        let normalized = (trimmed?.isEmpty == true) ? nil : trimmed

        do {
            let updated = try await workQueue.run {
                try engine.renameSession(id: id, name: normalized)
            }
            upsertSessions([updated])
            if activeSession?.id == updated.id {
                activeSession = updated
            }
        } catch {
            reportError(error)
        }
    }

    public func archiveSession(id: String, archived: Bool = true) async {
        guard let engine else { return }
        do {
            _ = try await workQueue.run {
                try engine.archiveSession(id: id, archived: archived)
            }
            if archived {
                sessions.removeAll { $0.id == id }
                if activeSession?.id == id {
                    resetActiveSessionState()
                    selectedSessionID = nil
                }
            }
            await loadSessions()
        } catch {
            reportError(error)
        }
    }

    public func deleteSession(id: String) async {
        guard let engine else { return }
        do {
            try await workQueue.run {
                try engine.deleteSession(id: id)
            }
            if let host = activeHostName {
                sessionCache.removeSession(hostName: host, sessionID: id)
            }
            sessions.removeAll { $0.id == id }
            if activeSession?.id == id {
                resetActiveSessionState()
                selectedSessionID = nil
            }
        } catch {
            reportError(error)
        }
    }

    // MARK: - Transcript & Messaging

    public func refreshSnapshot() async {
        guard let engine else { return }
        do {
            let snap = try await workQueue.run {
                try engine.getSnapshot()
            }
            applySnapshot(snap, resettingComposer: false)
        } catch {
            if case RcError.NotConnected = error {
                return
            }
            reportError(error)
        }
    }

    public func loadOlderHistory(limit: UInt32 = RcConstants.olderHistoryChunk) async {
        guard let engine, !isLoadingHistory, !isSyncingSession, hasMoreHistory else { return }
        let beforeSeq = transcript.first?.seq
        let targetSessionID = activeSession?.id
        isLoadingHistory = true
        defer { isLoadingHistory = false }

        do {
            let page = try await workQueue.run {
                try engine.loadOlderHistoryPage(beforeSeq: beforeSeq, limit: limit)
            }
            guard activeSession?.id == targetSessionID else { return }
            mergeTranscript(page.items)
            hasMoreHistory = page.hasMore
            saveActiveSessionCache()
        } catch {
            reportError(error)
        }
    }

    public func sendMessage() async {
        guard let engine else { return }
        let rawText = composerText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !rawText.isEmpty || !queuedAttachments.isEmpty || !uploadedFiles.isEmpty else {
            return
        }

        // `RcEngine.sendMessage` accepts inline `RcAttachment` items; include uploaded file
        // references in the message text so the agent can inspect uploaded artifacts directly.
        var composedText = rawText
        if !uploadedFiles.isEmpty {
            let refs = uploadedFiles.map { file in
                let shortHash = String(file.hash.prefix(12))
                return "[Uploaded file: \(file.name) (\(Self.formatByteCount(file.size)), sha256:\(shortHash))]"
            }
            if composedText.isEmpty {
                composedText = refs.joined(separator: "\n")
            } else {
                composedText += "\n\n" + refs.joined(separator: "\n")
            }
        }

        let attachmentsToSend = queuedAttachments
        let messageID = UUID().uuidString
        let previousText = composerText
        let previousAttachments = queuedAttachments
        let previousUploads = uploadedFiles

        composerText = ""
        queuedAttachments = []
        uploadedFiles = []
        turnActive = true

        do {
            try await workQueue.run {
                try engine.sendMessage(
                    text: composedText,
                    attachments: attachmentsToSend,
                    messageId: messageID
                )
            }
        } catch {
            // Restore unsent draft on failure so the user does not lose input.
            composerText = previousText
            queuedAttachments = previousAttachments
            uploadedFiles = previousUploads
            turnActive = false
            reportError(error)
        }
    }

    public func uploadAndQueueFile(name: String, mime: String, data: Data) async {
        guard let engine else { return }
        guard data.count <= RcConstants.maxUploadBytes else {
            showError("'\(name)' exceeds the \(Self.formatByteCount(UInt64(RcConstants.maxUploadBytes))) upload limit.")
            return
        }

        isUploading = true
        defer { isUploading = false }

        do {
            let uploaded = try await workQueue.run {
                try engine.uploadFile(name: name, mime: mime, bytes: data)
            }
            if !uploadedFiles.contains(where: { $0.hash == uploaded.hash }) {
                uploadedFiles.append(uploaded)
            }
            // For small images, also include inline bytes so vision models receive them directly.
            if mime.hasPrefix("image/") && data.count <= RcConstants.maxInlineImageBytes {
                queuedAttachments.append(RcAttachment(mime: mime, bytes: data, name: name))
            }
        } catch {
            reportError(error)
        }
    }

    public func removeUploadedFile(hash: String) {
        if let removed = uploadedFiles.first(where: { $0.hash == hash }) {
            uploadedFiles.removeAll { $0.hash == hash }
            queuedAttachments.removeAll { $0.name == removed.name }
        }
    }

    public func removeQueuedAttachment(at index: Int) {
        guard queuedAttachments.indices.contains(index) else { return }
        queuedAttachments.remove(at: index)
    }

    public func interrupt() async {
        guard let engine else { return }
        do {
            try await workQueue.run {
                try engine.interrupt()
            }
            turnActive = false
            scheduleSnapshotRefresh()
        } catch {
            reportError(error)
        }
    }

    // MARK: - Permissions & Questions

    public func replyPermission(
        id: String,
        decision: RcPermissionDecision,
        reason: String? = nil
    ) async {
        guard let engine else { return }
        let trimmedReason = reason?.trimmingCharacters(in: .whitespacesAndNewlines)
        let normalizedReason = (trimmedReason?.isEmpty == true) ? nil : trimmedReason

        do {
            try await workQueue.run {
                try engine.replyPermission(
                    requestId: id,
                    decision: decision,
                    reason: normalizedReason
                )
            }
            pendingPermissions.removeAll { $0.id == id }
            notifications.clearPermissionNotification(requestID: id)
            scheduleSnapshotRefresh()
        } catch {
            reportError(error)
        }
    }

    public func replyQuestion(
        id: String,
        selected: [UInt32],
        freeText: String?,
        cancelled: Bool
    ) async {
        guard let engine else { return }
        let trimmedText = freeText?.trimmingCharacters(in: .whitespacesAndNewlines)
        let answer = RcQuestionAnswer(
            selected: selected,
            freeText: (trimmedText?.isEmpty == true) ? nil : trimmedText,
            cancelled: cancelled
        )

        do {
            try await workQueue.run {
                try engine.replyQuestion(requestId: id, answers: answer)
            }
            pendingQuestions.removeAll { $0.id == id }
            notifications.clearQuestionNotification(requestID: id)
            scheduleSnapshotRefresh()
        } catch {
            reportError(error)
        }
    }

    // MARK: - Models, Settings, Auth & Tasks

    public func loadModels() async {
        guard let engine else { return }
        do {
            let list = try await workQueue.run {
                try engine.listModels()
            }
            models = list
        } catch {
            if case RcError.NotConnected = error { return }
            reportError(error)
        }
    }

    public func refreshModels() async {
        guard let engine else { return }
        do {
            let list = try await workQueue.run {
                try engine.refreshModels()
            }
            models = list
        } catch {
            reportError(error)
        }
    }

    public func setModel(provider: String, model: String) async {
        guard let engine else { return }
        do {
            try await workQueue.run {
                try engine.setModel(provider: provider, model: model)
            }
            await refreshSnapshot()
        } catch {
            reportError(error)
        }
    }

    public func setEffort(_ effort: String) async {
        guard let engine else { return }
        do {
            try await workQueue.run {
                try engine.setEffort(effort: effort)
            }
            await refreshSnapshot()
        } catch {
            reportError(error)
        }
    }

    public func setMode(_ mode: String) async {
        guard let engine else { return }
        do {
            try await workQueue.run {
                try engine.setMode(mode: mode)
            }
            await refreshSnapshot()
        } catch {
            reportError(error)
        }
    }

    public func loadAuth() async {
        guard let engine else { return }
        do {
            let providers = try await workQueue.run {
                try engine.listAuth()
            }
            authProviders = providers
        } catch {
            if case RcError.NotConnected = error { return }
            reportError(error)
        }
    }

    @discardableResult
    public func setApiKey(provider: String, key: String, newAccount: Bool) async -> Bool {
        guard let engine else { return false }
        let trimmed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            showError("API key cannot be empty.")
            return false
        }
        do {
            let providers = try await workQueue.run {
                try engine.setApiKey(provider: provider, key: trimmed, newAccount: newAccount)
            }
            authProviders = providers
            await refreshModels()
            return true
        } catch {
            reportError(error)
            return false
        }
    }

    public func loadTasks() async {
        guard let engine else { return }
        do {
            let updated = try await workQueue.run {
                try engine.listTasks()
            }
            tasks = updated
        } catch {
            if case RcError.NotConnected = error { return }
            reportError(error)
        }
    }

    // MARK: - Event Handling

    private func handleEvent(_ event: EngineEvent) {
        switch event {
        case let .connectionState(state):
            connectionState = state
            if let host = state.hostName {
                activeHostName = host
                if let machine = state.machineName,
                   let idx = hosts.firstIndex(where: { $0.name == host }),
                   hosts[idx].machineName != machine
                {
                    let h = hosts[idx]
                    hosts[idx] = RcHostInfo(
                        name: h.name,
                        relayUrl: h.relayUrl,
                        roomId: h.roomId,
                        deviceName: h.deviceName,
                        machineName: machine
                    )
                }
            }
            if case .disconnected = state {
                turnActive = false
                sessionStatuses = [:]
            }

        case let .sessionsChanged(updated):
            upsertSessions(updated)
            if let currentID = activeSession?.id,
               let match = updated.first(where: { $0.id == currentID })
            {
                activeSession = match
            }

        case let .sessionStatus(sessionID, status):
            sessionStatuses[sessionID] = status
            sessions = sortSessions(sessions)

        case let .transcriptUpdate(items):
            mergeTranscript(items)
            scheduleCacheSave()
            if items.contains(where: { $0.kind == "assistant" && $0.complete }) {
                scheduleSnapshotRefresh()
            }

        case let .permissionRequest(request):
            if let idx = pendingPermissions.firstIndex(where: { $0.id == request.id }) {
                pendingPermissions[idx] = request
            } else {
                pendingPermissions.append(request)
                notifications.notifyPermissionNeeded(
                    requestID: request.id,
                    hostName: activeHostName ?? "Pled host",
                    toolName: request.tool
                )
            }

        case let .questionRequest(request):
            if let idx = pendingQuestions.firstIndex(where: { $0.id == request.id }) {
                pendingQuestions[idx] = request
            } else {
                pendingQuestions.append(request)
                notifications.notifyQuestionAsked(
                    requestID: request.id,
                    hostName: activeHostName ?? "Pled host",
                    header: request.header
                )
            }

        case let .taskUpdate(task):
            if let idx = tasks.firstIndex(where: { $0.id == task.id }) {
                tasks[idx] = task
            } else {
                tasks.append(task)
            }
            tasks.sort { $0.startedAtMs > $1.startedAtMs }

        case let .modelsUpdated(updated):
            models = updated

        case let .authUpdated(auth):
            if let idx = authProviders.firstIndex(where: { $0.id == auth.id }) {
                authProviders[idx] = auth
            } else {
                authProviders.append(auth)
            }

        case let .error(message):
            showError(message)
            scheduleSnapshotRefresh()
        }
    }

    private func applySnapshot(
        _ snap: RcSnapshot,
        resettingComposer: Bool,
        transcriptOverride: [RcTranscriptItem]? = nil,
        hasMoreOverride: Bool? = nil
    ) {
        activeSnapshot = snap
        if connectionState.isConnected, case .connecting = snap.connection {
            // Keep confirmed connected state; never regress to stale connecting from snapshot.
        } else {
            connectionState = snap.connection
        }
        if let host = snap.connection.hostName {
            activeHostName = host
        }
        if let meta = snap.meta {
            let derived: String
            if !snap.pendingPermissions.isEmpty || !snap.pendingQuestions.isEmpty {
                derived = "needs_input"
            } else if snap.turnActive {
                derived = "working"
            } else {
                derived = "idle"
            }
            sessionStatuses[meta.id] = derived
        }
        activeSession = snap.meta
        transcript = transcriptOverride ?? snap.transcript.sorted { $0.seq < $1.seq }
        hasMoreHistory = hasMoreOverride ?? snap.hasMoreHistory
        pendingPermissions = snap.pendingPermissions
        pendingQuestions = snap.pendingQuestions
        tasks = snap.tasks.sorted { $0.startedAtMs > $1.startedAtMs }
        turnActive = snap.turnActive

        if resettingComposer {
            composerText = ""
            queuedAttachments = []
            uploadedFiles = []
        }
    }

    private func resetActiveSessionState() {
        cacheSaveTask?.cancel()
        cacheSaveTask = nil
        openingSessionID = nil
        isSyncingSession = false
        activeSnapshot = nil
        activeSession = nil
        transcript = []
        hasMoreHistory = false
        pendingPermissions = []
        pendingQuestions = []
        tasks = []
        turnActive = false
        queuedAttachments = []
        uploadedFiles = []
    }

    private static func reconcileTranscript(
        cachedItems: [RcTranscriptItem],
        cachedHasMore: Bool,
        snapItems: [RcTranscriptItem],
        snapHasMore: Bool
    ) -> (items: [RcTranscriptItem], hasMore: Bool) {
        if cachedItems.isEmpty {
            return (snapItems, snapHasMore)
        }
        if snapItems.isEmpty {
            return ([], snapHasMore)
        }
        let cachedMin = cachedItems.first!.seq
        let cachedMax = cachedItems.last!.seq
        let snapMin = snapItems.first!.seq
        let snapMax = snapItems.last!.seq
        if snapMax < cachedMin || snapMin > cachedMax || snapMin <= cachedMin {
            return (snapItems, snapHasMore)
        }
        var bySeq = Dictionary(uniqueKeysWithValues: cachedItems.map { ($0.seq, $0) })
        for item in snapItems {
            bySeq[item.seq] = item
        }
        return (bySeq.values.sorted { $0.seq < $1.seq }, cachedHasMore)
    }

    private func scheduleCacheSave() {
        cacheSaveTask?.cancel()
        cacheSaveTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 1_500_000_000)
            guard !Task.isCancelled else { return }
            self?.saveActiveSessionCache()
        }
    }

    private func flushActiveSessionCache() {
        cacheSaveTask?.cancel()
        cacheSaveTask = nil
        saveActiveSessionCache()
    }

    private func saveActiveSessionCache() {
        guard let host = activeHostName, !host.isEmpty,
              let meta = activeSession,
              !isSyncingSession
        else {
            return
        }
        let items = transcript
        let hasMore = hasMoreHistory
        let cache = sessionCache
        Task.detached(priority: .utility) {
            cache.save(
                hostName: host,
                sessionID: meta.id,
                meta: meta,
                items: items,
                hasMoreHistory: hasMore
            )
        }
    }

    private func upsertSessions(_ updated: [RcSessionMeta]) {
        var map = Dictionary(uniqueKeysWithValues: sessions.map { ($0.id, $0) })
        for item in updated {
            if item.status == "working" || item.status == "needs_input" || sessionStatuses[item.id] == nil {
                sessionStatuses[item.id] = item.status
            }
            map[item.id] = item
        }
        sessions = sortSessions(Array(map.values))
    }

    private func sortSessions(_ list: [RcSessionMeta]) -> [RcSessionMeta] {
        func priority(for session: RcSessionMeta) -> Int {
            switch sessionStatuses[session.id] ?? session.status {
            case "needs_input": return 2
            case "working": return 1
            default: return 0
            }
        }
        return list.sorted { lhs, rhs in
            let lp = priority(for: lhs)
            let rp = priority(for: rhs)
            if lp != rp {
                return lp > rp
            }
            if lhs.pinned != rhs.pinned {
                return lhs.pinned && !rhs.pinned
            }
            return lhs.updatedAtMs > rhs.updatedAtMs
        }
    }

    private func mergeTranscript(_ incoming: [RcTranscriptItem]) {
        guard !incoming.isEmpty else { return }
        var map = Dictionary(uniqueKeysWithValues: transcript.map { ($0.seq, $0) })
        for item in incoming {
            map[item.seq] = item
        }
        transcript = map.values.sorted { $0.seq < $1.seq }
    }

    private func scheduleSnapshotRefresh() {
        snapshotRefreshTask?.cancel()
        snapshotRefreshTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 250_000_000)
            guard !Task.isCancelled else { return }
            await self?.refreshSnapshot()
        }
    }

    private func reportError(_ error: Error) {
        if let rcError = error as? RcError {
            showError(rcError.displayMessage)
        } else {
            showError(error.localizedDescription)
        }
    }

    private static func ensureStateDirectory() throws -> URL {
        let base = try FileManager.default.url(
            for: .applicationSupportDirectory,
            in: .userDomainMask,
            appropriateFor: nil,
            create: true
        )
        var stateDir = base.appendingPathComponent("PledRC/state", isDirectory: true)
        try FileManager.default.createDirectory(
            at: stateDir,
            withIntermediateDirectories: true,
            attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
        )
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? stateDir.setResourceValues(values)
        return stateDir
    }

    public static func formatByteCount(_ bytes: UInt64) -> String {
        let formatter = ByteCountFormatter()
        formatter.allowedUnits = [.useBytes, .useKB, .useMB]
        formatter.countStyle = .file
        return formatter.string(fromByteCount: Int64(clamping: bytes))
    }
}
