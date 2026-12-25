import SwiftUI

struct PermissionCardView: View {
    let request: RcPermissionRequest
    let onReply: (RcPermissionDecision, String?) -> Void

    @State private var reason = ""
    @State private var isSubmitting = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: "hand.raised.fill")
                    .foregroundStyle(riskColor)
                    .font(.subheadline)
                VStack(alignment: .leading, spacing: 2) {
                    Text(request.title.isEmpty ? "Permission Request" : request.title)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(PledTheme.strong)
                    Text("\(request.agentName) • \(request.tool)")
                        .font(.caption2.monospaced())
                        .foregroundStyle(PledTheme.dim)
                }
                Spacer()
                if let risk = request.risk, !risk.isEmpty {
                    Text(risk.uppercased())
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(riskColor)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(riskColor.opacity(0.12))
                        .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                                .strokeBorder(riskColor.opacity(0.32), lineWidth: 1)
                        )
                }
            }

            if !request.detail.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    Text(request.detail)
                        .font(.system(.caption, design: .monospaced))
                        .foregroundStyle(PledTheme.strong)
                        .textSelection(.enabled)
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .pledCard(fill: PledTheme.sidebar, border: PledTheme.line, cornerRadius: PledRadii.sm)
            }

            if let projectRule = request.projectRule, !projectRule.isEmpty {
                Text("Project rule: \(projectRule)")
                    .font(.caption2.monospaced())
                    .foregroundStyle(PledTheme.dim)
            }

            TextField("Optional note or denial reason", text: $reason)
                .font(.caption)
                .foregroundStyle(PledTheme.strong)
                .padding(8)
                .pledCard(fill: PledTheme.surface2, border: PledTheme.line, cornerRadius: PledRadii.sm)

            VStack(spacing: 8) {
                HStack(spacing: 8) {
                    decisionButton(
                        "Allow once",
                        decision: .allowOnce,
                        background: PledTheme.accent,
                        border: .clear,
                        foreground: PledTheme.onAccent
                    )
                    decisionButton(
                        "Session",
                        decision: .allowSession,
                        background: PledTheme.raised,
                        border: PledTheme.lineStrong,
                        foreground: PledTheme.strong
                    )
                }
                HStack(spacing: 8) {
                    decisionButton(
                        "Project",
                        decision: .allowProject,
                        background: PledTheme.raised,
                        border: PledTheme.lineStrong,
                        foreground: PledTheme.strong
                    )
                    decisionButton(
                        "Deny",
                        decision: .deny,
                        background: PledTheme.redSoft,
                        border: PledTheme.red.opacity(0.35),
                        foreground: PledTheme.red
                    )
                }
            }
            .disabled(isSubmitting)
        }
        .padding(12)
        .pledCard(fill: PledTheme.surface, border: riskColor.opacity(0.45), cornerRadius: PledRadii.md)
    }

    private func decisionButton(
        _ title: String,
        decision: RcPermissionDecision,
        background: Color,
        border: Color,
        foreground: Color
    ) -> some View {
        Button {
            isSubmitting = true
            onReply(decision, reason)
        } label: {
            Text(title)
                .font(.caption.weight(.semibold))
                .frame(maxWidth: .infinity)
                .padding(.vertical, 8)
                .foregroundStyle(foreground)
                .background(background)
                .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous)
                        .strokeBorder(border, lineWidth: 1)
                )
        }
    }

    private var riskColor: Color {
        switch request.risk {
        case "catastrophic":
            return PledTheme.red
        case "confirm":
            return PledTheme.yellow
        case "safe", "low":
            return PledTheme.green
        default:
            return PledTheme.dim
        }
    }
}
