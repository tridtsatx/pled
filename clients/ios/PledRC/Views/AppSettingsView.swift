import SwiftUI

/// App appearance, scaling, density, and transcript display settings
/// styled after Pled Harness desktop flat settings rows.
struct AppSettingsView: View {
    @EnvironmentObject private var settings: AppSettingsStore
    @Environment(\.dismiss) private var dismiss

    var showsDoneButton: Bool = true

    private let previewCode = """
    let count = tests.filter(\\.passed).count
    print("Passed \\(count) checks across workspace targets")
    """

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                livePreviewSection
                appearanceSection
                connectionSection
                transcriptSection

                if !settings.isDefault {
                    resetAllButton
                }
            }
            .padding(16)
        }
        .background(PledTheme.background.ignoresSafeArea())
        .navigationTitle("App Settings")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if showsDoneButton {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }

    // MARK: - Live Preview

    private var livePreviewSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            sectionHeading("Preview")

            let space = settings.spacingFactor
            let ui = CGFloat(settings.clampedUiScale)

            VStack(alignment: .leading, spacing: 10 * space) {
                // Mini borderless surface user block
                VStack(alignment: .leading, spacing: 4 * space) {
                    Text("Run the iOS tests and summarize any failures.")
                        .font(.system(size: settings.effectiveBodySize))
                        .foregroundStyle(PledTheme.strong)
                        .frame(maxWidth: .infinity, alignment: .leading)

                    Text("Turn 1")
                        .font(.system(size: max(9, settings.effectiveBodySize - 4)))
                        .foregroundStyle(PledTheme.faint)
                }
                .padding(.horizontal, 12 * ui)
                .padding(.top, 10 * space)
                .padding(.bottom, 7 * space)
                .background(PledTheme.surface)
                .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))

                // Thinking row reflecting showThinking live
                VStack(alignment: .leading, spacing: 3 * space) {
                    HStack(spacing: 5 * ui) {
                        Image(systemName: settings.showThinking ? "chevron.down" : "chevron.right")
                            .font(.system(size: max(8, 9 * ui), weight: .semibold))
                            .foregroundStyle(PledTheme.faint)
                        Text("Thought")
                            .font(.system(size: max(10, settings.effectiveBodySize - 2)))
                            .foregroundStyle(PledTheme.dim)
                        Text("0.4s")
                            .font(.system(size: max(9, settings.effectiveCodeSize - 2), design: .monospaced))
                            .foregroundStyle(PledTheme.faint)
                    }

                    if settings.showThinking {
                        HStack(alignment: .top, spacing: 8 * ui) {
                            Rectangle()
                                .fill(PledTheme.lineStrong)
                                .frame(width: 2)
                            Text("Running swift test to verify parser and link checks.")
                                .font(.system(size: max(10, settings.effectiveBodySize - 2)))
                                .foregroundStyle(PledTheme.dim)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .padding(.leading, 6 * ui)
                    }
                }

                // Single-line tool row
                HStack(spacing: 6 * ui) {
                    Image(systemName: "chevron.right")
                        .font(.system(size: max(8, 9 * ui), weight: .semibold))
                        .foregroundStyle(PledTheme.faint)
                        .frame(width: 10 * ui)
                    Image(systemName: "terminal")
                        .font(.system(size: max(10, 12 * ui)))
                        .foregroundStyle(PledTheme.dim)
                        .frame(width: 14 * ui)
                    Text("Bash")
                        .font(.system(size: max(10, settings.effectiveBodySize - 2), weight: .medium))
                        .foregroundStyle(PledTheme.strong)
                        .fixedSize(horizontal: true, vertical: false)
                    HStack(spacing: 0) {
                        Text("$ ")
                            .foregroundStyle(PledTheme.dim)
                        Text("swift test")
                            .foregroundStyle(PledTheme.foreground)
                    }
                    .font(.system(size: max(10, settings.effectiveCodeSize - 1), design: .monospaced))
                    .lineLimit(1)
                    .truncationMode(.tail)
                    Spacer(minLength: 4)
                    Text("1.2s")
                        .font(.system(size: max(9, settings.effectiveCodeSize - 2), design: .monospaced))
                        .foregroundStyle(PledTheme.faint)
                    Image(systemName: "checkmark")
                        .font(.system(size: max(9, 11 * ui), weight: .semibold))
                        .foregroundStyle(PledTheme.green)
                }
                .padding(.horizontal, 4)
                .frame(minHeight: 26 * space * ui)

                // Bare assistant line
                Text("All checks passed cleanly with zero regressions.")
                    .font(.system(size: settings.effectiveBodySize))
                    .foregroundStyle(PledTheme.foreground)
                    .frame(maxWidth: .infinity, alignment: .leading)

                // 2-line code block
                previewCodeBlock(space: space, ui: ui)
            }
            .padding(12 * space)
            .pledCard(fill: PledTheme.background, border: PledTheme.line, cornerRadius: PledRadii.md)
        }
    }

    private func previewCodeBlock(space: CGFloat, ui: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("swift")
                    .font(.system(size: max(9, settings.effectiveCodeSize - 2), weight: .medium, design: .monospaced))
                    .foregroundStyle(PledTheme.dim)
                Spacer()
                Text(settings.wrapCode ? "Wrapped" : "Scroll")
                    .font(.system(size: max(9, settings.effectiveCodeSize - 2)))
                    .foregroundStyle(PledTheme.faint)
            }
            .padding(.horizontal, 10 * ui)
            .frame(minHeight: 26 * space * ui)
            .background(PledTheme.surface)

            Divider().overlay(PledTheme.line)

            if settings.wrapCode {
                Text(previewCode)
                    .font(.system(size: settings.effectiveCodeSize, design: .monospaced))
                    .foregroundStyle(PledTheme.strong)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(10 * space)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                ScrollView(.horizontal, showsIndicators: true) {
                    Text(previewCode)
                        .font(.system(size: settings.effectiveCodeSize, design: .monospaced))
                        .foregroundStyle(PledTheme.strong)
                        .padding(10 * space)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
        .pledCard(fill: PledTheme.sidebar, border: PledTheme.line, cornerRadius: PledRadii.md)
    }

    // MARK: - Appearance Section

    private var appearanceSection: some View {
        VStack(alignment: .leading, spacing: 0) {
            sectionHeading("Appearance")
                .padding(.bottom, 6)

            Divider().overlay(PledTheme.line)

            // Theme
            VStack(alignment: .leading, spacing: 10) {
                rowHeader(
                    title: "Theme",
                    description: "Choose dark, light, or follow the system appearance.",
                    defaultHint: "Dark",
                    isModified: settings.isThemeModeModified,
                    onReset: {
                        withAnimation(.easeOut(duration: 0.14)) {
                            settings.resetThemeMode()
                        }
                    }
                )

                PledSegmentedControl(
                    options: [
                        ("dark", "Dark"),
                        ("light", "Light"),
                        ("system", "System"),
                    ],
                    selection: Binding(
                        get: { settings.normalizedThemeMode },
                        set: { value in
                            withAnimation(.easeOut(duration: 0.14)) {
                                settings.setThemeMode(value)
                            }
                        }
                    )
                )
            }
            .padding(.vertical, 12)

            Divider().overlay(PledTheme.line)

            // UI Scale
            scaleRow(
                title: "UI scale",
                description: "Scales transcript chrome, spacing rhythm, and text.",
                percent: settings.uiScalePercent,
                range: AppSettingsStore.Ranges.uiScale,
                value: Binding(
                    get: { settings.clampedUiScale },
                    set: { settings.setUiScale($0) }
                ),
                isModified: settings.isUiScaleModified,
                onDecrement: { settings.stepUiScale(by: -AppSettingsStore.Ranges.scaleStep) },
                onIncrement: { settings.stepUiScale(by: AppSettingsStore.Ranges.scaleStep) },
                onReset: { settings.resetUiScale() }
            )

            Divider().overlay(PledTheme.line)

            // Font size
            scaleRow(
                title: "Font size",
                description: "Adjusts message prose and heading sizes.",
                percent: settings.fontScalePercent,
                range: AppSettingsStore.Ranges.fontScale,
                value: Binding(
                    get: { settings.clampedFontScale },
                    set: { settings.setFontScale($0) }
                ),
                isModified: settings.isFontScaleModified,
                onDecrement: { settings.stepFontScale(by: -AppSettingsStore.Ranges.scaleStep) },
                onIncrement: { settings.stepFontScale(by: AppSettingsStore.Ranges.scaleStep) },
                onReset: { settings.resetFontScale() }
            )

            Divider().overlay(PledTheme.line)

            // Code font size
            scaleRow(
                title: "Code font size",
                description: "Adjusts monospace code blocks, diffs, and tool summaries.",
                percent: settings.codeFontScalePercent,
                range: AppSettingsStore.Ranges.codeFontScale,
                value: Binding(
                    get: { settings.clampedCodeFontScale },
                    set: { settings.setCodeFontScale($0) }
                ),
                isModified: settings.isCodeFontScaleModified,
                onDecrement: { settings.stepCodeFontScale(by: -AppSettingsStore.Ranges.scaleStep) },
                onIncrement: { settings.stepCodeFontScale(by: AppSettingsStore.Ranges.scaleStep) },
                onReset: { settings.resetCodeFontScale() }
            )

            Divider().overlay(PledTheme.line)

            // Density
            VStack(alignment: .leading, spacing: 10) {
                rowHeader(
                    title: "Density",
                    description: "Controls vertical padding and spacing between transcript rows.",
                    defaultHint: "Default",
                    isModified: settings.isDensityModified,
                    onReset: {
                        withAnimation(.easeOut(duration: 0.14)) {
                            settings.resetDensity()
                        }
                    }
                )

                PledSegmentedControl(
                    options: [
                        ("compact", "Compact"),
                        ("default", "Default"),
                        ("comfortable", "Comfortable"),
                    ],
                    selection: Binding(
                        get: { settings.normalizedDensity },
                        set: { value in
                            withAnimation(.easeOut(duration: 0.14)) {
                                settings.setDensity(value)
                            }
                        }
                    )
                )
            }
            .padding(.vertical, 12)

            Divider().overlay(PledTheme.line)
        }
    }

    // MARK: - Connection Section

    private var connectionSection: some View {
        VStack(alignment: .leading, spacing: 0) {
            sectionHeading("Connection")
                .padding(.bottom, 6)

            Divider().overlay(PledTheme.line)

            toggleRow(
                title: "Auto-connect to last host",
                description: "Automatically reconnect to the most recently used host on launch.",
                defaultHint: "On",
                isOn: Binding(
                    get: { settings.autoConnectLastHost },
                    set: { value in
                        withAnimation(.easeOut(duration: 0.14)) {
                            settings.autoConnectLastHost = value
                        }
                    }
                ),
                isModified: settings.isAutoConnectLastHostModified,
                onReset: {
                    withAnimation(.easeOut(duration: 0.14)) {
                        settings.resetAutoConnectLastHost()
                    }
                }
            )

            Divider().overlay(PledTheme.line)
        }
    }

    // MARK: - Transcript Section

    private var transcriptSection: some View {
        VStack(alignment: .leading, spacing: 0) {
            sectionHeading("Transcript")
                .padding(.bottom, 6)

            Divider().overlay(PledTheme.line)

            toggleRow(
                title: "Show thinking expanded",
                description: "Open reasoning rows by default in chat transcripts.",
                defaultHint: "Off",
                isOn: Binding(
                    get: { settings.showThinking },
                    set: { value in
                        withAnimation(.easeOut(duration: 0.14)) {
                            settings.showThinking = value
                        }
                    }
                ),
                isModified: settings.isShowThinkingModified,
                onReset: {
                    withAnimation(.easeOut(duration: 0.14)) {
                        settings.resetShowThinking()
                    }
                }
            )

            Divider().overlay(PledTheme.line)

            toggleRow(
                title: "Wrap long code lines",
                description: "Soft-wrap code blocks and tool output instead of scrolling horizontally.",
                defaultHint: "Off",
                isOn: Binding(
                    get: { settings.wrapCode },
                    set: { value in
                        withAnimation(.easeOut(duration: 0.14)) {
                            settings.wrapCode = value
                        }
                    }
                ),
                isModified: settings.isWrapCodeModified,
                onReset: {
                    withAnimation(.easeOut(duration: 0.14)) {
                        settings.resetWrapCode()
                    }
                }
            )

            Divider().overlay(PledTheme.line)
        }
    }

    // MARK: - Reset All

    private var resetAllButton: some View {
        Button {
            withAnimation(.easeOut(duration: 0.16)) {
                settings.resetAll()
            }
        } label: {
            Label("Reset appearance to defaults", systemImage: "arrow.counterclockwise")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(PledTheme.strong)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 10)
                .pledCard(fill: PledTheme.surface, border: PledTheme.lineStrong, cornerRadius: PledRadii.md)
        }
        .buttonStyle(.plain)
        .padding(.top, 4)
    }

    // MARK: - Flat Row Builders

    private func sectionHeading(_ title: String) -> some View {
        Text(title.uppercased())
            .font(.caption2.weight(.semibold))
            .tracking(0.8)
            .foregroundStyle(PledTheme.faint)
    }

    private func rowHeader(
        title: String,
        description: String,
        defaultHint: String,
        isModified: Bool,
        onReset: @escaping () -> Void
    ) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .center, spacing: 6) {
                Text(title)
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(PledTheme.strong)

                if isModified {
                    Circle()
                        .fill(PledTheme.yellow)
                        .frame(width: 6, height: 6)
                        .accessibilityLabel("Modified")
                }

                Spacer(minLength: 8)

                if isModified {
                    Button("Reset", action: onReset)
                        .font(.caption.weight(.medium))
                        .foregroundStyle(PledTheme.dim)
                        .buttonStyle(.plain)
                        .accessibilityLabel("Reset \(title)")
                }
            }

            Text(description)
                .font(.caption)
                .foregroundStyle(PledTheme.dim)

            if isModified {
                Text("default: \(defaultHint)")
                    .font(.caption2.monospaced())
                    .foregroundStyle(PledTheme.faint)
            }
        }
    }

    private func scaleRow(
        title: String,
        description: String,
        percent: Int,
        range: ClosedRange<Double>,
        value: Binding<Double>,
        isModified: Bool,
        onDecrement: @escaping () -> Void,
        onIncrement: @escaping () -> Void,
        onReset: @escaping () -> Void
    ) -> some View {
        let canDecrement = value.wrappedValue > range.lowerBound + 0.001
        let canIncrement = value.wrappedValue < range.upperBound - 0.001

        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text(title)
                            .font(.system(size: 14, weight: .medium))
                            .foregroundStyle(PledTheme.strong)

                        if isModified {
                            Circle()
                                .fill(PledTheme.yellow)
                                .frame(width: 6, height: 6)
                                .accessibilityLabel("Modified")
                        }
                    }

                    Text(description)
                        .font(.caption)
                        .foregroundStyle(PledTheme.dim)

                    if isModified {
                        Text("default: 100%")
                            .font(.caption2.monospaced())
                            .foregroundStyle(PledTheme.faint)
                    }
                }

                Spacer(minLength: 8)

                VStack(alignment: .trailing, spacing: 4) {
                    HStack(spacing: 4) {
                        stepButton(systemName: "minus", enabled: canDecrement, label: "Decrease \(title)") {
                            onDecrement()
                        }

                        Text("\(percent)%")
                            .font(.caption.monospacedDigit().weight(.medium))
                            .foregroundStyle(PledTheme.strong)
                            .frame(minWidth: 44, alignment: .center)

                        stepButton(systemName: "plus", enabled: canIncrement, label: "Increase \(title)") {
                            onIncrement()
                        }
                    }

                    if isModified {
                        Button("Reset", action: onReset)
                            .font(.caption.weight(.medium))
                            .foregroundStyle(PledTheme.dim)
                            .buttonStyle(.plain)
                            .accessibilityLabel("Reset \(title)")
                    }
                }
            }

            Slider(
                value: value,
                in: range,
                step: AppSettingsStore.Ranges.scaleStep
            )
            .tint(PledTheme.accent)
            .accessibilityLabel(title)
            .accessibilityValue("\(percent)%")
        }
        .padding(.vertical, 12)
    }

    private func stepButton(
        systemName: String,
        enabled: Bool,
        label: String,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(enabled ? PledTheme.foreground : PledTheme.faint)
                .frame(width: 26, height: 26)
                .background(PledTheme.surface)
                .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                        .strokeBorder(PledTheme.line, lineWidth: 1)
                )
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityLabel(label)
    }

    private func toggleRow(
        title: String,
        description: String,
        defaultHint: String,
        isOn: Binding<Bool>,
        isModified: Bool,
        onReset: @escaping () -> Void
    ) -> some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(title)
                        .font(.system(size: 14, weight: .medium))
                        .foregroundStyle(PledTheme.strong)

                    if isModified {
                        Circle()
                            .fill(PledTheme.yellow)
                            .frame(width: 6, height: 6)
                            .accessibilityLabel("Modified")
                    }
                }

                Text(description)
                    .font(.caption)
                    .foregroundStyle(PledTheme.dim)

                if isModified {
                    HStack(spacing: 8) {
                        Text("default: \(defaultHint)")
                            .font(.caption2.monospaced())
                            .foregroundStyle(PledTheme.faint)

                        Button("Reset", action: onReset)
                            .font(.caption2.weight(.medium))
                            .foregroundStyle(PledTheme.dim)
                            .buttonStyle(.plain)
                            .accessibilityLabel("Reset \(title)")
                    }
                }
            }

            Spacer(minLength: 8)

            Toggle(title, isOn: isOn)
                .labelsHidden()
                .tint(PledTheme.accent)
        }
        .padding(.vertical, 12)
    }
}

private struct PledSegmentedControl<Value: Hashable>: View {
    let options: [(value: Value, label: String)]
    @Binding var selection: Value

    var body: some View {
        HStack(spacing: 2) {
            ForEach(Array(options.enumerated()), id: \.offset) { _, option in
                let isSelected = (selection == option.value)
                Button {
                    selection = option.value
                } label: {
                    Text(option.label)
                        .font(.caption.weight(isSelected ? .semibold : .medium))
                        .foregroundStyle(isSelected ? PledTheme.strong : PledTheme.dim)
                        .frame(maxWidth: .infinity)
                        .frame(height: 30)
                        .background(isSelected ? PledTheme.sel : Color.clear)
                        .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(isSelected ? .isSelected : [])
            }
        }
        .padding(2)
        .background(PledTheme.surface)
        .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous)
                .strokeBorder(PledTheme.line, lineWidth: 1)
        )
    }
}
