import SwiftUI

#if canImport(UIKit)
import UIKit
#endif

/// Pure native SwiftUI Markdown renderer backed by `MarkdownParser` (zero WebView / HTML).
struct MarkdownTextView: View {
    let markdown: String
    var baseColor: Color = PledTheme.foreground
    @EnvironmentObject private var settings: AppSettingsStore

    private var blocks: [MarkdownBlock] {
        MarkdownParser.parse(markdown)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8 * settings.spacingFactor) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                blockView(block)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func blockView(_ block: MarkdownBlock) -> some View {
        let space = settings.spacingFactor
        let bodyFont = Font.system(size: settings.effectiveBodySize)

        switch block {
        case let .heading(level, spans):
            inlineText(spans, baseFont: headingFont(for: level), color: PledTheme.strong)
                .padding(.top, (level <= 2 ? 4 : 2) * space)

        case let .paragraph(spans):
            inlineText(spans, baseFont: bodyFont, color: baseColor)
                .textSelection(.enabled)

        case let .bulletList(items):
            VStack(alignment: .leading, spacing: 4 * space) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, spans in
                    HStack(alignment: .top, spacing: 8) {
                        Text("•")
                            .foregroundStyle(PledTheme.dim)
                            .font(.system(size: settings.effectiveBodySize, weight: .semibold))
                        inlineText(spans, baseFont: bodyFont, color: baseColor)
                            .textSelection(.enabled)
                    }
                }
            }

        case let .orderedList(start, items):
            VStack(alignment: .leading, spacing: 4 * space) {
                ForEach(Array(items.enumerated()), id: \.offset) { idx, spans in
                    HStack(alignment: .top, spacing: 8) {
                        Text("\(start + idx).")
                            .foregroundStyle(PledTheme.dim)
                            .font(.system(size: max(11, settings.effectiveBodySize - 1), weight: .semibold).monospacedDigit())
                            .frame(minWidth: 20, alignment: .trailing)
                        inlineText(spans, baseFont: bodyFont, color: baseColor)
                            .textSelection(.enabled)
                    }
                }
            }

        case let .codeBlock(language, code):
            CodeBlockView(language: language, code: code)

        case let .blockquote(nested):
            HStack(alignment: .top, spacing: 10) {
                RoundedRectangle(cornerRadius: PledRadii.xs, style: .continuous)
                    .fill(PledTheme.lineStrong)
                    .frame(width: 2)
                VStack(alignment: .leading, spacing: 6 * space) {
                    ForEach(Array(nested.enumerated()), id: \.offset) { _, child in
                        AnyView(blockView(child))
                    }
                }
            }
            .padding(.vertical, 2 * space)

        case .thematicBreak:
            Divider()
                .overlay(PledTheme.lineStrong)
                .padding(.vertical, 4 * space)
        }
    }

    private func inlineText(_ spans: [MarkdownInline], baseFont: Font, color: Color) -> Text {
        Text(buildAttributedString(from: spans, color: color))
            .font(baseFont)
    }

    private func buildAttributedString(from spans: [MarkdownInline], color: Color) -> AttributedString {
        var output = AttributedString()
        for span in spans {
            output += attributed(for: span, color: color, bold: false, italic: false, strike: false)
        }
        return output
    }

    private func attributed(
        for span: MarkdownInline,
        color: Color,
        bold: Bool,
        italic: Bool,
        strike: Bool
    ) -> AttributedString {
        switch span {
        case let .text(string):
            var attr = AttributedString(string)
            attr.foregroundColor = color
            if bold {
                attr.inlinePresentationIntent = italic ? [.stronglyEmphasized, .emphasized] : .stronglyEmphasized
            } else if italic {
                attr.inlinePresentationIntent = .emphasized
            }
            if strike {
                attr.strikethroughStyle = .single
            }
            return attr

        case let .code(code):
            var attr = AttributedString(code)
            attr.font = .system(size: settings.effectiveCodeSize, design: .monospaced)
            attr.foregroundColor = PledTheme.accentText
            attr.backgroundColor = PledTheme.surface
            return attr

        case let .strong(children):
            var out = AttributedString()
            for child in children {
                out += attributed(for: child, color: PledTheme.strong, bold: true, italic: italic, strike: strike)
            }
            return out

        case let .emphasis(children):
            var out = AttributedString()
            for child in children {
                out += attributed(for: child, color: color, bold: bold, italic: true, strike: strike)
            }
            return out

        case let .strikethrough(children):
            var out = AttributedString()
            for child in children {
                out += attributed(for: child, color: PledTheme.dim, bold: bold, italic: italic, strike: true)
            }
            return out

        case let .link(label, rawURL):
            var attr = AttributedString(label)
            attr.foregroundColor = PledTheme.accentText
            attr.underlineStyle = .single
            if MarkdownParser.isSafeLinkURL(rawURL), let url = URL(string: rawURL) {
                attr.link = url
            }
            return attr
        }
    }

    private func headingFont(for level: Int) -> Font {
        let base = settings.effectiveBodySize
        switch level {
        case 1: return .system(size: base * 1.40, weight: .bold)
        case 2: return .system(size: base * 1.24, weight: .semibold)
        case 3: return .system(size: base * 1.12, weight: .semibold)
        default: return .system(size: base, weight: .semibold)
        }
    }
}

private struct CodeBlockView: View {
    let language: String?
    let code: String
    @EnvironmentObject private var settings: AppSettingsStore
    @State private var copied = false

    var body: some View {
        let space = settings.spacingFactor
        let codeSize = settings.effectiveCodeSize

        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(language?.lowercased() ?? "code")
                    .font(.system(size: max(9, codeSize - 2), weight: .medium, design: .monospaced))
                    .foregroundStyle(PledTheme.dim)
                Spacer()
                Button {
                    #if canImport(UIKit)
                    UIPasteboard.general.string = code
                    #endif
                    copied = true
                    Task {
                        try? await Task.sleep(nanoseconds: 1_500_000_000)
                        copied = false
                    }
                } label: {
                    Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
                        .font(.system(size: max(9, codeSize - 2), weight: .medium))
                        .foregroundStyle(copied ? PledTheme.green : PledTheme.dim)
                }
                .buttonStyle(.plain)
            }
            .padding(.horizontal, 10)
            .frame(minHeight: 32 * space)
            .background(PledTheme.surface)

            Divider().overlay(PledTheme.line)

            let codeText = Text(SyntaxHighlighter.highlight(code: code, language: language))
                .font(.system(size: codeSize, design: .monospaced))
                .textSelection(.enabled)
                .padding(10 * space)
                .frame(maxWidth: .infinity, alignment: .leading)

            if settings.wrapCode {
                codeText
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                ScrollView(.horizontal, showsIndicators: true) {
                    codeText
                }
            }
        }
        .pledCard(fill: PledTheme.sidebar, border: PledTheme.line, cornerRadius: PledRadii.md)
    }
}
