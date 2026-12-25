import SwiftUI

struct TasksSheetView: View {
    @EnvironmentObject private var store: RcStore
    @Environment(\.dismiss) private var dismiss

    private var subagentMessages: [RcTranscriptItem] {
        store.transcript.filter { $0.kind == "agent_message" }
    }

    var body: some View {
        List {
            Section {
                if store.tasks.isEmpty {
                    Text("No active or recent background tasks.")
                        .font(.subheadline)
                        .foregroundStyle(PledTheme.dim)
                        .listRowBackground(PledTheme.surface)
                } else {
                    ForEach(store.tasks, id: \.id) { task in
                        taskRow(task)
                            .listRowBackground(PledTheme.surface)
                            .listRowSeparatorTint(PledTheme.line)
                    }
                }
            } header: {
                Text("Background Tasks (\(store.tasks.count))")
            }

            if !subagentMessages.isEmpty {
                Section {
                    ForEach(subagentMessages, id: \.seq) { item in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Label(item.title ?? "Subagent", systemImage: "person.2.wave.2")
                                    .font(.subheadline.weight(.semibold))
                                    .foregroundStyle(PledTheme.strong)
                                Spacer()
                                Text("#\(item.seq)")
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(PledTheme.faint)
                            }
                            Text(item.text)
                                .font(.caption)
                                .foregroundStyle(PledTheme.foreground)
                                .lineLimit(4)
                        }
                        .padding(.vertical, 4)
                        .listRowBackground(PledTheme.surface)
                        .listRowSeparatorTint(PledTheme.line)
                    }
                } header: {
                    Text("Subagent Activity")
                }
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(PledTheme.background)
        .navigationTitle("Tasks & Subagents")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Close") { dismiss() }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    Task { await store.loadTasks() }
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .accessibilityLabel("Refresh tasks")
            }
        }
        .task {
            await store.loadTasks()
        }
    }

    private func taskRow(_ task: RcTaskInfo) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(task.label.isEmpty ? task.id : task.label)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(PledTheme.strong)
                    Text(task.command)
                        .font(.caption.monospaced())
                        .foregroundStyle(PledTheme.foreground)
                        .lineLimit(2)
                }
                Spacer()
                statusBadge(for: task)
            }

            if let percent = task.percent {
                ProgressView(value: Double(max(0, min(100, percent))), total: 100)
                    .tint(PledTheme.accent)
            }

            if let message = task.progressMessage, !message.isEmpty {
                Text(message)
                    .font(.caption2)
                    .foregroundStyle(PledTheme.dim)
            }

            HStack(spacing: 10) {
                Text("Owner: \(task.owner)")
                Text(RcStore.formatByteCount(task.outputBytes))
                if let exitCode = task.exitCode {
                    Text("exit \(exitCode)")
                        .foregroundStyle(exitCode == 0 ? PledTheme.green : PledTheme.red)
                }
                if task.warnings > 0 {
                    Text("\(task.warnings) warn")
                        .foregroundStyle(PledTheme.yellow)
                }
                if task.errors > 0 {
                    Text("\(task.errors) err")
                        .foregroundStyle(PledTheme.red)
                }
                if task.timedOut {
                    Text("timed out")
                        .foregroundStyle(PledTheme.red)
                }
            }
            .font(.caption2.monospaced())
            .foregroundStyle(PledTheme.faint)
        }
        .padding(.vertical, 4)
    }

    private func statusBadge(for task: RcTaskInfo) -> some View {
        let fg: Color
        let bg: Color
        let border: Color
        switch task.status {
        case "running":
            fg = PledTheme.accentText
            bg = PledTheme.accentSoft
            border = PledTheme.accentLine
        case "completed":
            fg = PledTheme.green
            bg = PledTheme.greenSoft
            border = PledTheme.green.opacity(0.32)
        case "failed", "killed":
            fg = PledTheme.red
            bg = PledTheme.redSoft
            border = PledTheme.red.opacity(0.32)
        default:
            fg = PledTheme.dim
            bg = PledTheme.surface2
            border = PledTheme.line
        }

        return HStack(spacing: 4) {
            if task.status == "running" {
                PledBrailleSpinner(color: fg, size: 11, live: true)
            }
            Text(task.status.capitalized)
                .font(.caption2.weight(.semibold))
                .foregroundStyle(fg)
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 2)
        .background(bg)
        .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                .strokeBorder(border, lineWidth: 1)
        )
    }
}
