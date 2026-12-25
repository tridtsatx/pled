import SwiftUI

/// Collapsible transcript row matching Pled Harness desktop GUI grammar:
/// - `reasoning`: bare collapsible `> Thought` row with a 2pt `lineStrong` left bar when open.
/// - `tool_call` / `bash_command`: single-line compact row expanding into a bordered
///   `surface` / `sidebar` card with `diffAdd` / `diffDel` line tinting.
struct ToolRowView: View {
    let item: RcTranscriptItem
    @EnvironmentObject private var settings: AppSettingsStore
    @State private var isExpanded = false
    @State private var userToggledThinking: Bool?

    private var reasoningExpanded: Bool {
        userToggledThinking ?? settings.showThinking
    }

    private var isReasoning: Bool {
        item.kind == "reasoning"
    }

    private var isBashCommand: Bool {
        item.kind == "bash_command"
    }

    private var isRunning: Bool {
        item.status == "running" || (isReasoning && !item.complete)
    }

    private var isFailure: Bool {
        if let code = item.exitCode, code != 0 {
            return true
        }
        return item.status == "error" || item.status == "denied"
    }

    private var toolLabel: String {
        if isBashCommand {
            return "Bash"
        }
        if let name = item.toolName, !name.isEmpty {
            return name
        }
        return item.title ?? "Tool"
    }

    private var toolSummary: String? {
        if isBashCommand {
            guard let title = item.title?.trimmingCharacters(in: .whitespacesAndNewlines),
                  !title.isEmpty
            else {
                return nil
            }
            return singleLine(title)
        }
        if let name = item.toolName, !name.isEmpty,
           let title = item.title?.trimmingCharacters(in: .whitespacesAndNewlines),
           !title.isEmpty,
           title != name
        {
            return singleLine(title)
        }
        return nil
    }

    private var kindIcon: String {
        if isBashCommand {
            return "terminal"
        }
        let lower = (item.toolName ?? "").lowercased()
        if lower.contains("read") || lower.contains("file") || lower.contains("open") {
            return "doc.text"
        }
        if lower.contains("edit") || lower.contains("write") || lower.contains("patch") {
            return "square.and.pencil"
        }
        if lower.contains("search") || lower.contains("grep") || lower.contains("find") {
            return "magnifyingglass"
        }
        if lower.contains("list") || lower.contains("dir") {
            return "list.bullet"
        }
        if lower.contains("web") || lower.contains("fetch") {
            return "globe"
        }
        return "wrench.and.screwdriver"
    }

    private var diffSummary: DiffSummary? {
        if let decoded = DiffParser.decodeDiffStat(fromTranscriptJSON: item.json),
           decoded.added > 0 || decoded.removed > 0
        {
            return decoded
        }
        if DiffParser.looksLikeDiff(item.text) {
            let summary = DiffParser.summarize(DiffParser.parse(item.text))
            if summary.added > 0 || summary.removed > 0 {
                return summary
            }
        }
        return nil
    }

    var body: some View {
        Group {
            if isReasoning {
                reasoningView
            } else {
                toolView
            }
        }
        .onChange(of: settings.showThinking) { _, _ in
            userToggledThinking = nil
        }
    }

    private var reasoningView: some View {
        let space = settings.spacingFactor
        let bodySize = settings.effectiveBodySize
        let codeSize = settings.effectiveCodeSize
        let expanded = reasoningExpanded

        return VStack(alignment: .leading, spacing: 4 * space) {
            Button {
                guard !item.text.isEmpty else { return }
                withAnimation(.easeOut(duration: 0.16)) {
                    userToggledThinking = !expanded
                }
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: expanded ? "chevron.down" : "chevron.right")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(PledTheme.faint)
                        .frame(width: 10)

                    if isRunning {
                        PledBrailleSpinner(color: PledTheme.dim, size: 12, live: true)
                    }

                    Text(isRunning ? "Thinking..." : "Thought")
                        .font(.system(size: max(10, bodySize - 2)))
                        .foregroundStyle(PledTheme.dim)

                    if let durationMs = item.durationMs, !isRunning {
                        Text(formatDuration(durationMs))
                            .font(.system(size: max(9, codeSize - 2), design: .monospaced))
                            .foregroundStyle(PledTheme.faint)
                    }

                    Spacer(minLength: 4)
                }
                .padding(.horizontal, 4)
                .frame(minHeight: 24 * space)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if expanded && !item.text.isEmpty {
                HStack(alignment: .top, spacing: 10) {
                    Rectangle()
                        .fill(PledTheme.lineStrong)
                        .frame(width: 2)
                    Text(item.text.trimmingCharacters(in: .whitespacesAndNewlines))
                        .font(.system(size: max(10, bodySize - 2)))
                        .foregroundStyle(PledTheme.dim)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.leading, 8)
                .padding(.vertical, 2 * space)
            }
        }
    }

    private var toolView: some View {
        let canExpand = !item.text.isEmpty
        let space = settings.spacingFactor
        let bodySize = settings.effectiveBodySize
        let codeSize = settings.effectiveCodeSize

        return VStack(alignment: .leading, spacing: 0) {
            Button {
                guard canExpand else { return }
                withAnimation(.easeOut(duration: 0.16)) {
                    isExpanded.toggle()
                }
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: isExpanded ? "chevron.down" : "chevron.right")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(canExpand ? PledTheme.faint : .clear)
                        .frame(width: 10)

                    Image(systemName: kindIcon)
                        .font(.system(size: 12))
                        .foregroundStyle(isFailure ? PledTheme.red : PledTheme.dim)
                        .frame(width: 15)

                    Text(toolLabel)
                        .font(.system(size: max(10, bodySize - 2), weight: .medium))
                        .foregroundStyle(isFailure ? PledTheme.red : PledTheme.strong)
                        .fixedSize(horizontal: true, vertical: false)

                    if let summary = toolSummary {
                        if isBashCommand {
                            HStack(spacing: 0) {
                                Text("$ ")
                                    .foregroundStyle(PledTheme.dim)
                                Text(summary)
                                    .foregroundStyle(PledTheme.foreground)
                            }
                            .font(.system(size: max(10, codeSize - 1), design: .monospaced))
                            .lineLimit(1)
                            .truncationMode(.tail)
                        } else {
                            Text(summary)
                                .font(.system(size: max(10, codeSize - 1), design: .monospaced))
                                .foregroundStyle(PledTheme.foreground)
                                .lineLimit(1)
                                .truncationMode(.middle)
                        }
                    }

                    Spacer(minLength: 4)

                    if let diff = diffSummary, !isRunning {
                        HStack(spacing: 4) {
                            Text("+\(diff.added)")
                                .foregroundStyle(PledTheme.green)
                            if diff.removed > 0 {
                                Text("−\(diff.removed)")
                                    .foregroundStyle(PledTheme.red)
                            }
                        }
                        .font(.system(size: max(9, codeSize - 2), design: .monospaced))
                    }

                    if let durationMs = item.durationMs, !isRunning {
                        Text(formatDuration(durationMs))
                            .font(.system(size: max(9, codeSize - 2), design: .monospaced))
                            .foregroundStyle(PledTheme.faint)
                    }

                    if let exitCode = item.exitCode, exitCode != 0 {
                        Text("exit \(exitCode)")
                            .font(.system(size: max(9, codeSize - 2), design: .monospaced))
                            .foregroundStyle(PledTheme.red)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2 * space)
                            .background(PledTheme.redSoft)
                            .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                                    .strokeBorder(PledTheme.red.opacity(0.32), lineWidth: 1)
                            )
                    }

                    statusTrailingIcon
                }
                .padding(.horizontal, isExpanded ? 10 : 4)
                .frame(minHeight: 28 * space)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if isExpanded && canExpand {
                Divider().overlay(PledTheme.line)
                expandedBody
                    .background(PledTheme.sidebar)
            }
        }
        .background(isExpanded ? PledTheme.surface : Color.clear)
        .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous)
                .strokeBorder(isExpanded ? PledTheme.line : Color.clear, lineWidth: 1)
        )
    }

    @ViewBuilder
    private var statusTrailingIcon: some View {
        if isRunning {
            PledBrailleSpinner(color: PledTheme.dim, size: 12, live: true)
        } else if isFailure {
            Image(systemName: "xmark")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(PledTheme.red)
        } else if item.status == "backgrounded" {
            Image(systemName: "arrow.up.right.square")
                .font(.system(size: 11))
                .foregroundStyle(PledTheme.yellow)
        } else if item.status == "ok" || item.exitCode == 0 {
            Image(systemName: "checkmark")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(PledTheme.green)
        }
    }

    @ViewBuilder
    private var expandedBody: some View {
        let space = settings.spacingFactor
        let codeSize = settings.effectiveCodeSize

        if DiffParser.looksLikeDiff(item.text) {
            let lines = DiffParser.parse(item.text)
            let diffStack = VStack(alignment: .leading, spacing: 0) {
                ForEach(lines) { line in
                    Text(line.text.isEmpty ? " " : line.text)
                        .font(.system(size: codeSize, design: .monospaced))
                        .foregroundStyle(diffTextColor(line.kind))
                        .fixedSize(horizontal: !settings.wrapCode, vertical: true)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 1.5 * space)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(diffBackground(line.kind))
                }
            }
            .padding(.vertical, 6 * space)

            if settings.wrapCode {
                diffStack
                    .textSelection(.enabled)
            } else {
                ScrollView(.horizontal, showsIndicators: true) {
                    diffStack
                }
                .textSelection(.enabled)
            }
        } else {
            let outputText = Text(item.text)
                .font(.system(size: codeSize, design: .monospaced))
                .foregroundStyle(PledTheme.foreground)
                .textSelection(.enabled)
                .padding(10 * space)
                .frame(maxWidth: .infinity, alignment: .leading)

            if settings.wrapCode {
                outputText
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                ScrollView(.horizontal, showsIndicators: true) {
                    outputText
                }
            }
        }

        if item.truncated {
            Text("Output truncated by host.")
                .font(.system(size: max(9, settings.effectiveBodySize - 4)))
                .foregroundStyle(PledTheme.faint)
                .padding(.horizontal, 10)
                .padding(.bottom, 8 * space)
        }
    }

    private func diffBackground(_ kind: DiffLineKind) -> Color {
        switch kind {
        case .added:
            return PledTheme.diffAdd
        case .removed:
            return PledTheme.diffDel
        case .hunkHeader:
            return PledTheme.surface
        case .fileHeader, .context, .meta:
            return .clear
        }
    }

    private func diffTextColor(_ kind: DiffLineKind) -> Color {
        switch kind {
        case .added:
            return PledTheme.green
        case .removed:
            return PledTheme.red
        case .hunkHeader:
            return PledTheme.dim
        case .fileHeader:
            return PledTheme.strong
        case .meta:
            return PledTheme.faint
        case .context:
            return PledTheme.foreground
        }
    }

    private func singleLine(_ text: String) -> String {
        text.replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "\r", with: " ")
    }

    private func formatDuration(_ ms: UInt64) -> String {
        if ms < 1000 {
            return "\(ms)ms"
        }
        return String(format: "%.1fs", Double(ms) / 1000.0)
    }
}
