import SwiftUI

struct QuestionCardView: View {
    let request: RcQuestionRequest
    let onAnswer: ([UInt32], String?, Bool) -> Void

    @State private var selectedIndices: Set<UInt32> = []
    @State private var freeText = ""
    @State private var isSubmitting = false

    private var canSubmit: Bool {
        !selectedIndices.isEmpty || !freeText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: "questionmark.circle.fill")
                    .foregroundStyle(PledTheme.accentText)
                    .font(.subheadline)
                VStack(alignment: .leading, spacing: 2) {
                    Text(request.header.isEmpty ? "Question" : request.header)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(PledTheme.strong)
                    Text(request.multiSelect ? "\(request.agentName) • Select one or more" : request.agentName)
                        .font(.caption2)
                        .foregroundStyle(PledTheme.dim)
                }
            }

            Text(request.question)
                .font(.subheadline)
                .foregroundStyle(PledTheme.foreground)

            if !request.options.isEmpty {
                VStack(spacing: 6) {
                    ForEach(Array(request.options.enumerated()), id: \.offset) { offset, option in
                        let idx = UInt32(offset)
                        let isSelected = selectedIndices.contains(idx)
                        Button {
                            toggle(idx)
                        } label: {
                            HStack(alignment: .top, spacing: 10) {
                                Image(systemName: selectionIcon(isSelected: isSelected))
                                    .foregroundStyle(isSelected ? PledTheme.accentText : PledTheme.faint)
                                    .padding(.top, 2)

                                VStack(alignment: .leading, spacing: 2) {
                                    HStack(spacing: 6) {
                                        Text(option.label)
                                            .font(.subheadline.weight(.medium))
                                            .foregroundStyle(PledTheme.strong)
                                        if option.recommended {
                                            Text("Recommended")
                                                .font(.caption2.weight(.medium))
                                                .foregroundStyle(PledTheme.accentText)
                                                .padding(.horizontal, 6)
                                                .padding(.vertical, 2)
                                                .background(PledTheme.accentSoft)
                                                .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
                                                .overlay(
                                                    RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                                                        .strokeBorder(PledTheme.accentLine, lineWidth: 1)
                                                )
                                        }
                                    }
                                    if !option.description.isEmpty {
                                        Text(option.description)
                                            .font(.caption)
                                            .foregroundStyle(PledTheme.dim)
                                            .multilineTextAlignment(.leading)
                                    }
                                }
                                Spacer()
                            }
                            .padding(10)
                            .pledCard(
                                fill: isSelected ? PledTheme.sel : PledTheme.surface2,
                                border: isSelected ? PledTheme.lineStrong : PledTheme.line,
                                cornerRadius: PledRadii.md
                            )
                        }
                        .buttonStyle(.plain)
                    }
                }
            }

            TextField("Optional custom answer", text: $freeText, axis: .vertical)
                .font(.caption)
                .foregroundStyle(PledTheme.strong)
                .lineLimit(1...4)
                .padding(8)
                .pledCard(fill: PledTheme.surface2, border: PledTheme.line, cornerRadius: PledRadii.sm)

            HStack(spacing: 8) {
                Button {
                    isSubmitting = true
                    onAnswer([], nil, true)
                } label: {
                    Text("Cancel")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(PledTheme.foreground)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        .background(PledTheme.raised)
                        .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous)
                                .strokeBorder(PledTheme.lineStrong, lineWidth: 1)
                        )
                }

                Button {
                    isSubmitting = true
                    let sorted = selectedIndices.sorted()
                    onAnswer(sorted, freeText, false)
                } label: {
                    Text("Submit Answer")
                        .font(.caption.weight(.semibold))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                        .foregroundStyle(canSubmit ? PledTheme.onAccent : PledTheme.faint)
                        .background(canSubmit ? PledTheme.accent : PledTheme.surface)
                        .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous)
                                .strokeBorder(canSubmit ? Color.clear : PledTheme.line, lineWidth: 1)
                        )
                }
                .disabled(!canSubmit || isSubmitting)
            }
            .disabled(isSubmitting)
        }
        .padding(12)
        .pledCard(fill: PledTheme.surface, border: PledTheme.lineStrong, cornerRadius: PledRadii.md)
    }

    private func toggle(_ index: UInt32) {
        if request.multiSelect {
            if selectedIndices.contains(index) {
                selectedIndices.remove(index)
            } else {
                selectedIndices.insert(index)
            }
        } else {
            selectedIndices = [index]
        }
    }

    private func selectionIcon(isSelected: Bool) -> String {
        if request.multiSelect {
            return isSelected ? "checkmark.square.fill" : "square"
        }
        return isSelected ? "largecircle.fill.circle" : "circle"
    }
}
