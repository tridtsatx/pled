import SwiftUI

#if canImport(UIKit)
import UIKit
#endif

struct ChatView: View {
    let sessionID: String
    @EnvironmentObject private var store: RcStore
    @EnvironmentObject private var settings: AppSettingsStore

    @State private var showTasksSheet = false
    @State private var autoFollow = true
    @State private var showScrollPill = false
    @State private var pendingScrollTask: Task<Void, Never>?

    private var runningTaskCount: Int {
        store.tasks.filter { $0.status == "running" }.count
    }

    private var userTurnNumbers: [UInt64: Int] {
        var numbers: [UInt64: Int] = [:]
        var turn = 0
        for item in store.transcript where item.kind == "user" {
            turn += 1
            numbers[item.seq] = turn
        }
        return numbers
    }

    var body: some View {
        let turnNumbers = userTurnNumbers
        let space = settings.spacingFactor
        VStack(spacing: 0) {
            if let meta = store.activeSession, meta.parentSession != nil {
                lineageBanner(meta)
            }

            if store.isSyncingSession && !store.transcript.isEmpty {
                HStack(spacing: 6) {
                    PledBrailleSpinner(color: PledTheme.dim, size: 11, live: true)
                    Text("Syncing…")
                        .font(.caption2.monospaced())
                        .foregroundStyle(PledTheme.dim)
                    Spacer()
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 5 * space)
                .background(PledTheme.surface)
                .overlay(alignment: .bottom) {
                    Divider().overlay(PledTheme.line)
                }
            }

            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10 * space) {
                        if store.hasMoreHistory {
                            Button {
                                Task { await store.loadOlderHistory() }
                            } label: {
                                HStack(spacing: 6) {
                                    if store.isLoadingHistory {
                                        PledBrailleSpinner(color: PledTheme.dim, size: 12, live: true)
                                    } else {
                                        Image(systemName: "arrow.up.circle")
                                    }
                                    Text(store.isLoadingHistory ? "Loading history..." : "Load older history")
                                }
                                .font(.caption.weight(.medium))
                                .foregroundStyle(PledTheme.foreground)
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 8)
                                .pledCard(fill: PledTheme.surface, border: PledTheme.line, cornerRadius: PledRadii.md)
                            }
                            .disabled(store.isLoadingHistory || store.isSyncingSession)
                            .onAppear {
                                if !store.isLoadingHistory && !store.isSyncingSession {
                                    Task { await store.loadOlderHistory() }
                                }
                            }
                        }

                        if store.isSyncingSession && store.transcript.isEmpty {
                            HStack(spacing: 8) {
                                PledBrailleSpinner(color: PledTheme.dim, size: 12, live: true)
                                Text("Loading session…")
                                    .font(.caption.monospaced())
                                    .foregroundStyle(PledTheme.dim)
                            }
                            .frame(maxWidth: .infinity, alignment: .center)
                            .padding(.vertical, 32)
                        }

                        ForEach(store.transcript, id: \.seq) { item in
                            transcriptRow(item, turnNumber: turnNumbers[item.seq])
                                .id(item.seq)
                                .contextMenu {
                                    if !item.text.isEmpty {
                                        Button("Copy", systemImage: "doc.on.doc") {
                                            #if canImport(UIKit)
                                            UIPasteboard.general.string = item.text
                                            #endif
                                        }
                                    }
                                    Button("Branch from here", systemImage: "arrow.triangle.branch") {
                                        Task {
                                            await store.branchFromItem(item, exclusive: false)
                                        }
                                    }
                                    Button(
                                        item.kind == "user" ? "Branch before & edit" : "Branch before here",
                                        systemImage: "pencil.and.outline"
                                    ) {
                                        Task {
                                            await store.branchFromItem(item, exclusive: true)
                                        }
                                    }
                                }
                        }

                        ForEach(store.pendingPermissions, id: \.id) { perm in
                            PermissionCardView(request: perm) { decision, reason in
                                Task {
                                    await store.replyPermission(id: perm.id, decision: decision, reason: reason)
                                }
                            }
                            .id("perm-\(perm.id)")
                        }

                        ForEach(store.pendingQuestions, id: \.id) { question in
                            QuestionCardView(request: question) { selected, freeText, cancelled in
                                Task {
                                    await store.replyQuestion(
                                        id: question.id,
                                        selected: selected,
                                        freeText: freeText,
                                        cancelled: cancelled
                                    )
                                }
                            }
                            .id("question-\(question.id)")
                        }

                        if store.turnActive {
                            HStack(spacing: 8) {
                                PledBrailleSpinner(color: PledTheme.dim, size: 12, live: true)
                                Text("Working…")
                                    .font(.caption.monospaced())
                                    .foregroundStyle(PledTheme.dim)
                            }
                            .padding(.horizontal, 4)
                            .padding(.vertical, 2 * space)
                            .id("working-indicator")
                        }

                        Color.clear
                            .frame(height: 1)
                            .id("bottom-anchor")
                            .onAppear {
                                autoFollow = true
                                showScrollPill = false
                            }
                            .onDisappear {
                                showScrollPill = true
                            }
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 12 * space)
                }
                .background(PledTheme.background)
                .simultaneousGesture(
                    DragGesture(minimumDistance: 8).onChanged { value in
                        if value.translation.height > 12 {
                            autoFollow = false
                        }
                    }
                )
                .overlay(alignment: .bottom) {
                    if !autoFollow && showScrollPill && !store.transcript.isEmpty {
                        Button {
                            autoFollow = true
                            showScrollPill = false
                            scrollToBottom(proxy, animated: true)
                        } label: {
                            HStack(spacing: 4) {
                                Image(systemName: "arrow.down")
                                    .font(.system(size: 11, weight: .semibold))
                                Text("New output")
                                    .font(.caption2.weight(.medium))
                            }
                            .foregroundStyle(PledTheme.onAccent)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            .background(PledTheme.accent)
                            .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                        }
                        .padding(.bottom, 10)
                    }
                }
                .onChange(of: store.transcript.count) { _, _ in
                    scrollToBottomIfNeeded(proxy)
                }
                .onChange(of: store.transcript.last?.text.count ?? 0) { _, _ in
                    scrollToBottomIfNeeded(proxy)
                }
                .onChange(of: store.pendingPermissions.count) { _, _ in
                    scrollToBottomIfNeeded(proxy)
                }
                .onChange(of: store.pendingQuestions.count) { _, _ in
                    scrollToBottomIfNeeded(proxy)
                }
                .onChange(of: store.turnActive) { _, _ in
                    scrollToBottomIfNeeded(proxy)
                }
                .onAppear {
                    autoFollow = true
                    scrollToBottom(proxy, animated: false)
                }
            }

            ComposerBar()
        }
        .background(PledTheme.background.ignoresSafeArea())
        .navigationTitle(store.activeSession?.title ?? "Chat")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    showTasksSheet = true
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "checklist")
                        if runningTaskCount > 0 {
                            Text("\(runningTaskCount)")
                                .font(.caption2.monospacedDigit().weight(.bold))
                                .foregroundStyle(PledTheme.onAccent)
                                .padding(.horizontal, 5)
                                .padding(.vertical, 1)
                                .background(PledTheme.accent)
                                .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
                        }
                    }
                }
                .accessibilityLabel("Tasks and subagents")
            }
        }
        .sheet(isPresented: $showTasksSheet) {
            NavigationStack {
                TasksSheetView()
            }
            .environmentObject(store)
            .environmentObject(settings)
            .preferredColorScheme(settings.colorScheme)
            .tint(PledTheme.accent)
        }
        .task(id: sessionID) {
            if store.activeSession?.id != sessionID {
                await store.attachSession(id: sessionID)
            }
        }
    }

    private func lineageBanner(_ meta: RcSessionMeta) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "arrow.triangle.branch")
                .font(.caption2)
                .foregroundStyle(PledTheme.dim)
            if let seq = meta.branchedFromSeq {
                Text("Branched from parent session at #\(seq)")
            } else {
                Text("Branched from parent session")
            }
            Spacer()
        }
        .font(.caption2.weight(.medium))
        .foregroundStyle(PledTheme.dim)
        .padding(.horizontal, 14)
        .padding(.vertical, 6 * settings.spacingFactor)
        .background(PledTheme.surface)
        .overlay(alignment: .bottom) {
            Divider().overlay(PledTheme.line)
        }
    }

    @ViewBuilder
    private func transcriptRow(_ item: RcTranscriptItem, turnNumber: Int?) -> some View {
        let space = settings.spacingFactor
        let bodySize = settings.effectiveBodySize

        switch item.kind {
        case "user":
            VStack(alignment: .leading, spacing: 6 * space) {
                Text(item.text)
                    .font(.system(size: bodySize))
                    .foregroundStyle(PledTheme.strong)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)

                if let turnNumber {
                    Text("Turn \(turnNumber)")
                        .font(.system(size: max(9, bodySize - 4)))
                        .foregroundStyle(PledTheme.faint)
                }
            }
            .padding(.horizontal, 14)
            .padding(.top, 12 * space)
            .padding(.bottom, 8 * space)
            .background(PledTheme.surface)
            .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))

        case "assistant":
            VStack(alignment: .leading, spacing: 6 * space) {
                if item.agent != "main" {
                    Text(item.agent)
                        .font(.system(size: max(10, settings.effectiveCodeSize - 2), design: .monospaced))
                        .foregroundStyle(PledTheme.dim)
                }
                MarkdownTextView(markdown: item.text, baseColor: PledTheme.foreground)
                if !item.complete {
                    HStack(spacing: 6) {
                        PledBrailleSpinner(color: PledTheme.dim, size: 12, live: true)
                        Text("Streaming…")
                            .font(.system(size: max(9, bodySize - 4)))
                            .foregroundStyle(PledTheme.faint)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 2 * space)

        case "reasoning", "tool_call", "bash_command":
            ToolRowView(item: item)

        case "notice":
            HStack(spacing: 8) {
                Image(systemName: "info.circle")
                    .font(.system(size: max(10, bodySize - 3)))
                    .foregroundStyle(PledTheme.yellow)
                Text(item.text)
                    .font(.system(size: max(10, bodySize - 3)))
                    .foregroundStyle(PledTheme.foreground)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8 * space)
            .frame(maxWidth: .infinity, alignment: .leading)
            .pledCard(fill: PledTheme.yellowSoft, border: PledTheme.yellow.opacity(0.4), cornerRadius: PledRadii.md)

        case "agent_message":
            VStack(alignment: .leading, spacing: 6 * space) {
                Label(item.title ?? "Subagent", systemImage: "person.2.wave.2")
                    .font(.system(size: max(9, bodySize - 4), weight: .semibold))
                    .foregroundStyle(PledTheme.dim)
                MarkdownTextView(markdown: item.text, baseColor: PledTheme.foreground)
            }
            .padding(12 * space)
            .pledCard(fill: PledTheme.surface, border: PledTheme.line, cornerRadius: PledRadii.md)

        case "permission", "question":
            // Historical inline record; active interactive cards render below via pendingPermissions/pendingQuestions.
            HStack(spacing: 6) {
                Image(systemName: item.kind == "permission" ? "hand.raised" : "questionmark.circle")
                    .font(.system(size: max(9, bodySize - 4)))
                    .foregroundStyle(PledTheme.faint)
                Text(item.title ?? item.kind.capitalized)
                    .font(.system(size: max(10, bodySize - 3), weight: .medium))
                    .foregroundStyle(PledTheme.dim)
                    .lineLimit(1)
            }
            .padding(.horizontal, 4)
            .padding(.vertical, 2 * space)

        case "images", "files":
            HStack(spacing: 6) {
                Image(systemName: item.kind == "images" ? "photo" : "paperclip")
                    .font(.system(size: max(9, bodySize - 4)))
                    .foregroundStyle(PledTheme.faint)
                Text(item.kind == "images" ? "Attached images" : "Attached files")
                    .font(.system(size: max(10, bodySize - 3)))
                    .foregroundStyle(PledTheme.dim)
            }
            .padding(.horizontal, 4)
            .padding(.vertical, 2 * space)

        default:
            if !item.text.isEmpty {
                Text(item.text)
                    .font(.system(size: max(10, bodySize - 3)))
                    .foregroundStyle(PledTheme.foreground)
                    .padding(10 * space)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .pledCard(fill: PledTheme.surface, border: PledTheme.line, cornerRadius: PledRadii.md)
            }
        }
    }

    private func scrollToBottomIfNeeded(_ proxy: ScrollViewProxy) {
        guard autoFollow else { return }
        pendingScrollTask?.cancel()
        pendingScrollTask = Task { @MainActor in
            try? await Task.sleep(nanoseconds: 40_000_000)
            guard !Task.isCancelled else { return }
            scrollToBottom(proxy, animated: true)
        }
    }

    private func scrollToBottom(_ proxy: ScrollViewProxy, animated: Bool) {
        if animated {
            withAnimation(.easeOut(duration: 0.16)) {
                proxy.scrollTo("bottom-anchor", anchor: .bottom)
            }
        } else {
            proxy.scrollTo("bottom-anchor", anchor: .bottom)
        }
    }
}
