import SwiftUI

struct SessionListView: View {
    @EnvironmentObject private var store: RcStore
    @EnvironmentObject private var settings: AppSettingsStore
    @State private var searchText = ""
    @State private var searchTask: Task<Void, Never>?
    @State private var showCreateSheet = false
    @State private var showTasksSheet = false
    @State private var showAppSettings = false
    @State private var sessionToRename: RcSessionMeta?
    @State private var renameDraft = ""
    @State private var sessionToDelete: RcSessionMeta?
    @State private var selectedChatSessionID: String?

    private var activeSessions: [RcSessionMeta] {
        store.sessions.filter { session in
            let status = store.sessionStatuses[session.id] ?? session.status
            return status == "needs_input" || status == "working"
        }
    }

    private var otherSessions: [RcSessionMeta] {
        let activeIDs = Set(activeSessions.map(\.id))
        return store.sessions.filter { !activeIDs.contains($0.id) }
    }

    @ViewBuilder
    private func sessionListRow(_ session: RcSessionMeta) -> some View {
        Button {
            Task {
                let ok = await store.attachSession(id: session.id)
                if ok {
                    selectedChatSessionID = session.id
                }
            }
        } label: {
            sessionRow(session)
        }
        .listRowBackground(PledTheme.surface)
        .listRowSeparatorTint(PledTheme.line)
        .swipeActions(edge: .leading, allowsFullSwipe: false) {
            Button {
                Task {
                    if let cloned = await store.cloneSession(id: session.id) {
                        selectedChatSessionID = cloned.id
                    }
                }
            } label: {
                Label("Clone", systemImage: "arrow.triangle.branch")
            }
            .tint(PledTheme.focus)
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            Button(role: .destructive) {
                sessionToDelete = session
            } label: {
                Label("Delete", systemImage: "trash")
            }

            Button {
                Task { await store.archiveSession(id: session.id, archived: true) }
            } label: {
                Label("Archive", systemImage: "archivebox")
            }
            .tint(PledTheme.yellow)
        }
        .contextMenu {
            Button("Rename", systemImage: "pencil") {
                renameDraft = session.name ?? session.title
                sessionToRename = session
            }
            Button("Clone", systemImage: "arrow.triangle.branch") {
                Task {
                    if let cloned = await store.cloneSession(id: session.id) {
                        selectedChatSessionID = cloned.id
                    }
                }
            }
            Button("Archive", systemImage: "archivebox") {
                Task { await store.archiveSession(id: session.id, archived: true) }
            }
            Divider()
            Button("Delete", systemImage: "trash", role: .destructive) {
                sessionToDelete = session
            }
        }
    }

    var body: some View {
        List {
            if store.sessions.isEmpty && !store.isSearchingSessions {
                Section {
                    VStack(spacing: 10) {
                        Image(systemName: "bubble.left.and.text.bubble.right")
                            .font(.largeTitle)
                            .foregroundStyle(PledTheme.dim)
                        Text(searchText.isEmpty ? "No Sessions Yet" : "No Matching Sessions")
                            .font(.headline)
                            .foregroundStyle(PledTheme.strong)
                        Text(searchText.isEmpty ? "Create a new session to start working on your host." : "Try a different search query.")
                            .font(.subheadline)
                            .foregroundStyle(PledTheme.dim)
                            .multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 28)
                    .listRowBackground(Color.clear)
                }
            } else {
                if !activeSessions.isEmpty {
                    Section("Active · \(activeSessions.count)") {
                        ForEach(activeSessions, id: \.id) { session in
                            sessionListRow(session)
                        }
                    }
                }
                if !otherSessions.isEmpty {
                    Section(activeSessions.isEmpty ? "" : "Sessions") {
                        ForEach(otherSessions, id: \.id) { session in
                            sessionListRow(session)
                        }
                    }
                }
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(PledTheme.background.ignoresSafeArea())
        .navigationTitle(store.activeHostDisplayName ?? "Sessions")
        .navigationBarTitleDisplayMode(.inline)
        .searchable(text: $searchText, prompt: "Search sessions")
        .onChange(of: searchText) { _, newValue in
            searchTask?.cancel()
            searchTask = Task {
                try? await Task.sleep(nanoseconds: 250_000_000)
                guard !Task.isCancelled else { return }
                await store.searchSessions(query: newValue)
            }
        }
        .refreshable {
            if searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                await store.loadSessions()
            } else {
                await store.searchSessions(query: searchText)
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button {
                    showAppSettings = true
                } label: {
                    Image(systemName: "gearshape")
                }
                .accessibilityLabel("App Settings")

                Button {
                    showTasksSheet = true
                } label: {
                    Image(systemName: "checklist")
                }
                .accessibilityLabel("Background Tasks")

                Button {
                    showCreateSheet = true
                } label: {
                    Image(systemName: "folder.badge.plus")
                }
                .accessibilityLabel("New Session in Folder")

                Button {
                    Task {
                        let created = await store.quickCreateSession()
                        if created, let createdID = store.activeSession?.id {
                            selectedChatSessionID = createdID
                        } else {
                            showCreateSheet = true
                        }
                    }
                } label: {
                    Image(systemName: "square.and.pencil")
                }
                .accessibilityLabel("New Session")
            }
        }
        .navigationDestination(item: $selectedChatSessionID) { sessionID in
            ChatView(sessionID: sessionID)
        }
        .sheet(isPresented: $showAppSettings) {
            NavigationStack {
                AppSettingsView()
            }
            .environmentObject(settings)
            .preferredColorScheme(settings.colorScheme)
            .tint(PledTheme.accent)
        }
        .sheet(isPresented: $showCreateSheet) {
            NavigationStack {
                CreateSessionSheet(existingCwds: store.availableCwds) { cwd in
                    Task {
                        let ok = await store.createSession(cwd: cwd)
                        if ok, let createdID = store.activeSession?.id {
                            showCreateSheet = false
                            selectedChatSessionID = createdID
                        }
                    }
                }
            }
            .environmentObject(store)
            .environmentObject(settings)
            .preferredColorScheme(settings.colorScheme)
            .tint(PledTheme.accent)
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
        .alert("Rename Session", isPresented: Binding(
            get: { sessionToRename != nil },
            set: { if !$0 { sessionToRename = nil } }
        )) {
            TextField("Session name (leave blank to clear)", text: $renameDraft)
            Button("Save") {
                if let target = sessionToRename {
                    let value = renameDraft
                    sessionToRename = nil
                    Task { await store.renameSession(id: target.id, name: value) }
                }
            }
            Button("Cancel", role: .cancel) {
                sessionToRename = nil
            }
        }
        .confirmationDialog(
            "Delete session?",
            isPresented: Binding(
                get: { sessionToDelete != nil },
                set: { if !$0 { sessionToDelete = nil } }
            ),
            titleVisibility: .visible
        ) {
            if let target = sessionToDelete {
                Button("Delete '\(target.title)'", role: .destructive) {
                    sessionToDelete = nil
                    Task { await store.deleteSession(id: target.id) }
                }
            }
            Button("Cancel", role: .cancel) {
                sessionToDelete = nil
            }
        } message: {
            Text("This permanently removes the session history on the host.")
        }
        .task {
            if store.sessions.isEmpty && store.connectionState.isConnected {
                await store.loadSessions()
            }
        }
    }

    private func sessionRow(_ session: RcSessionMeta) -> some View {
        let status = store.sessionStatuses[session.id] ?? session.status
        let isOpening = store.openingSessionID == session.id
        return VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .center, spacing: 6) {
                if isOpening || status == "working" {
                    PledBrailleSpinner(color: PledTheme.accentText, size: 12)
                } else if status == "needs_input" {
                    Circle()
                        .fill(PledTheme.yellow)
                        .frame(width: 6, height: 6)
                }
                if session.pinned {
                    Image(systemName: "pin.fill")
                        .font(.caption2)
                        .foregroundStyle(PledTheme.accentText)
                }
                Text(session.title)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(PledTheme.strong)
                    .lineLimit(2)
                Spacer()
                if isOpening {
                    Text("opening")
                        .font(.caption2.monospaced())
                        .foregroundStyle(PledTheme.accentText)
                } else if status == "needs_input" {
                    Text("needs you")
                        .font(.caption2.monospaced())
                        .foregroundStyle(PledTheme.yellow)
                } else if status == "working" {
                    Text("working")
                        .font(.caption2.monospaced())
                        .foregroundStyle(PledTheme.accentText)
                } else {
                    Text(Self.relativeTimestamp(session.updatedAtMs))
                        .font(.caption2)
                        .foregroundStyle(PledTheme.faint)
                }
            }

            if session.parentSession != nil {
                HStack(spacing: 4) {
                    Image(systemName: "arrow.triangle.branch")
                        .font(.caption2)
                    if let seq = session.branchedFromSeq {
                        Text("Branched @ #\(seq)")
                    } else {
                        Text("Branched")
                    }
                }
                .font(.caption2.weight(.medium))
                .foregroundStyle(PledTheme.dim)
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(PledTheme.surface2)
                .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                        .strokeBorder(PledTheme.line, lineWidth: 1)
                )
            }

            HStack(spacing: 8) {
                Text(session.cwd)
                    .font(.caption.monospaced())
                    .foregroundStyle(PledTheme.foreground)
                    .lineLimit(1)
                    .truncationMode(.head)

                if let branch = session.gitBranch, !branch.isEmpty {
                    HStack(spacing: 3) {
                        Text(branch)
                        if session.gitDirty == true {
                            Circle()
                                .fill(PledTheme.yellow)
                                .frame(width: 5, height: 5)
                        }
                    }
                    .font(.caption2.monospaced())
                    .foregroundStyle(PledTheme.dim)
                }
            }

            HStack(spacing: 6) {
                metaChip(session.model)
                metaChip(session.effort)
                metaChip(session.mode)
            }
        }
        .padding(.vertical, 4)
    }

    private func metaChip(_ text: String) -> some View {
        Text(text)
            .font(.caption2)
            .foregroundStyle(PledTheme.dim)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(PledTheme.surface2)
            .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                    .strokeBorder(PledTheme.line, lineWidth: 1)
            )
    }

    private static func relativeTimestamp(_ ms: UInt64) -> String {
        let date = Date(timeIntervalSince1970: TimeInterval(ms) / 1000.0)
        let formatter = RelativeDateTimeFormatter()
        formatter.unitsStyle = .abbreviated
        return formatter.localizedString(for: date, relativeTo: Date())
    }
}

private struct CreateSessionSheet: View {
    @Environment(\.dismiss) private var dismiss
    @EnvironmentObject private var store: RcStore

    let existingCwds: [String]
    let onCreate: (String) -> Void

    @State private var cwdInput = ""

    var body: some View {
        Form {
            Section("Working Directory") {
                TextField("/path/to/project", text: $cwdInput)
                    .font(.subheadline.monospaced())
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
            }

            if !existingCwds.isEmpty {
                Section("Recent Directories") {
                    ForEach(existingCwds, id: \.self) { path in
                        Button {
                            cwdInput = path
                        } label: {
                            HStack {
                                Text(path)
                                    .font(.footnote.monospaced())
                                    .foregroundStyle(PledTheme.strong)
                                    .lineLimit(1)
                                    .truncationMode(.head)
                                Spacer()
                                if cwdInput == path {
                                    Image(systemName: "checkmark")
                                        .foregroundStyle(PledTheme.accentText)
                                }
                            }
                        }
                    }
                }
            }
        }
        .scrollContentBackground(.hidden)
        .background(PledTheme.background)
        .navigationTitle("New Session")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") { dismiss() }
            }
            ToolbarItem(placement: .confirmationAction) {
                Button("Create") {
                    onCreate(cwdInput)
                }
                .disabled(cwdInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || store.isBusy)
            }
        }
        .onAppear {
            if cwdInput.isEmpty, let first = existingCwds.first {
                cwdInput = first
            }
        }
    }
}
