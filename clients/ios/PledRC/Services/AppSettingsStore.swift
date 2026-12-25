import SwiftUI

/// Persistent RC appearance and transcript preferences backed by `@AppStorage`.
final class AppSettingsStore: ObservableObject {
    enum Keys {
        static let themeMode = "pledrc.settings.themeMode"
        static let uiScale = "pledrc.settings.uiScale"
        static let fontScale = "pledrc.settings.fontScale"
        static let codeFontScale = "pledrc.settings.codeFontScale"
        static let density = "pledrc.settings.density"
        static let showThinking = "pledrc.settings.showThinking"
        static let wrapCode = "pledrc.settings.wrapCode"
        static let autoConnectLastHost = "pledrc.settings.autoConnectLastHost"
        static let lastActiveHostName = "pledrc.settings.lastActiveHostName"
    }

    enum Defaults {
        static let themeMode = "dark"
        static let uiScale = 1.0
        static let fontScale = 1.0
        static let codeFontScale = 1.0
        static let density = "default"
        static let showThinking = false
        static let wrapCode = false
        static let autoConnectLastHost = true
    }

    enum Ranges {
        static let uiScale: ClosedRange<Double> = 0.80...1.30
        static let fontScale: ClosedRange<Double> = 0.80...1.40
        static let codeFontScale: ClosedRange<Double> = 0.80...1.40
        static let scaleStep: Double = 0.05
    }

    static let themeModes: [String] = ["dark", "light", "system"]
    static let densities: [String] = ["compact", "default", "comfortable"]

    static let baseBodySize: CGFloat = 15
    static let baseCodeSize: CGFloat = 13

    private static let floatEpsilon = 0.001

    @AppStorage(Keys.themeMode) var themeMode: String = Defaults.themeMode
    @AppStorage(Keys.uiScale) var uiScale: Double = Defaults.uiScale
    @AppStorage(Keys.fontScale) var fontScale: Double = Defaults.fontScale
    @AppStorage(Keys.codeFontScale) var codeFontScale: Double = Defaults.codeFontScale
    @AppStorage(Keys.density) var density: String = Defaults.density
    @AppStorage(Keys.showThinking) var showThinking: Bool = Defaults.showThinking
    @AppStorage(Keys.wrapCode) var wrapCode: Bool = Defaults.wrapCode
    @AppStorage(Keys.autoConnectLastHost) var autoConnectLastHost: Bool = Defaults.autoConnectLastHost

    var normalizedThemeMode: String {
        Self.themeModes.contains(themeMode) ? themeMode : Defaults.themeMode
    }

    var normalizedDensity: String {
        Self.densities.contains(density) ? density : Defaults.density
    }

    var clampedUiScale: Double {
        Self.clampAndStep(uiScale, to: Ranges.uiScale)
    }

    var clampedFontScale: Double {
        Self.clampAndStep(fontScale, to: Ranges.fontScale)
    }

    var clampedCodeFontScale: Double {
        Self.clampAndStep(codeFontScale, to: Ranges.codeFontScale)
    }

    var colorScheme: ColorScheme? {
        switch normalizedThemeMode {
        case "light":
            return .light
        case "system":
            return nil
        default:
            return .dark
        }
    }

    var spacingFactor: CGFloat {
        switch normalizedDensity {
        case "compact":
            return 0.78
        case "comfortable":
            return 1.22
        default:
            return 1.0
        }
    }

    var effectiveBodySize: CGFloat {
        Self.baseBodySize * CGFloat(clampedUiScale) * CGFloat(clampedFontScale)
    }

    var effectiveCodeSize: CGFloat {
        Self.baseCodeSize * CGFloat(clampedUiScale) * CGFloat(clampedCodeFontScale)
    }

    var uiScalePercent: Int {
        Int((clampedUiScale * 100.0).rounded())
    }

    var fontScalePercent: Int {
        Int((clampedFontScale * 100.0).rounded())
    }

    var codeFontScalePercent: Int {
        Int((clampedCodeFontScale * 100.0).rounded())
    }

    var isThemeModeModified: Bool {
        normalizedThemeMode != Defaults.themeMode
    }

    var isUiScaleModified: Bool {
        abs(clampedUiScale - Defaults.uiScale) > Self.floatEpsilon
    }

    var isFontScaleModified: Bool {
        abs(clampedFontScale - Defaults.fontScale) > Self.floatEpsilon
    }

    var isCodeFontScaleModified: Bool {
        abs(clampedCodeFontScale - Defaults.codeFontScale) > Self.floatEpsilon
    }

    var isDensityModified: Bool {
        normalizedDensity != Defaults.density
    }

    var isShowThinkingModified: Bool {
        showThinking != Defaults.showThinking
    }

    var isWrapCodeModified: Bool {
        wrapCode != Defaults.wrapCode
    }

    var isAutoConnectLastHostModified: Bool {
        autoConnectLastHost != Defaults.autoConnectLastHost
    }

    var isDefault: Bool {
        !isThemeModeModified
            && !isUiScaleModified
            && !isFontScaleModified
            && !isCodeFontScaleModified
            && !isDensityModified
            && !isShowThinkingModified
            && !isWrapCodeModified
            && !isAutoConnectLastHostModified
    }

    static func clampAndStep(
        _ value: Double,
        to range: ClosedRange<Double>,
        step: Double = Ranges.scaleStep
    ) -> Double {
        let clamped = min(max(value, range.lowerBound), range.upperBound)
        guard step > 0 else { return clamped }
        let stepped = (clamped / step).rounded() * step
        let rounded = (stepped * 100.0).rounded() / 100.0
        return min(max(rounded, range.lowerBound), range.upperBound)
    }

    func setThemeMode(_ mode: String) {
        themeMode = Self.themeModes.contains(mode) ? mode : Defaults.themeMode
    }

    func setDensity(_ value: String) {
        density = Self.densities.contains(value) ? value : Defaults.density
    }

    func setUiScale(_ value: Double) {
        uiScale = Self.clampAndStep(value, to: Ranges.uiScale)
    }

    func stepUiScale(by delta: Double) {
        setUiScale(clampedUiScale + delta)
    }

    func setFontScale(_ value: Double) {
        fontScale = Self.clampAndStep(value, to: Ranges.fontScale)
    }

    func stepFontScale(by delta: Double) {
        setFontScale(clampedFontScale + delta)
    }

    func setCodeFontScale(_ value: Double) {
        codeFontScale = Self.clampAndStep(value, to: Ranges.codeFontScale)
    }

    func stepCodeFontScale(by delta: Double) {
        setCodeFontScale(clampedCodeFontScale + delta)
    }

    func resetThemeMode() {
        themeMode = Defaults.themeMode
    }

    func resetUiScale() {
        uiScale = Defaults.uiScale
    }

    func resetFontScale() {
        fontScale = Defaults.fontScale
    }

    func resetCodeFontScale() {
        codeFontScale = Defaults.codeFontScale
    }

    func resetDensity() {
        density = Defaults.density
    }

    func resetShowThinking() {
        showThinking = Defaults.showThinking
    }

    func resetWrapCode() {
        wrapCode = Defaults.wrapCode
    }

    func resetAutoConnectLastHost() {
        autoConnectLastHost = Defaults.autoConnectLastHost
    }

    func resetAll() {
        themeMode = Defaults.themeMode
        uiScale = Defaults.uiScale
        fontScale = Defaults.fontScale
        codeFontScale = Defaults.codeFontScale
        density = Defaults.density
        showThinking = Defaults.showThinking
        wrapCode = Defaults.wrapCode
        autoConnectLastHost = Defaults.autoConnectLastHost
    }
}
