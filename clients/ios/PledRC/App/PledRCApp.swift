import SwiftUI

@main
struct PledRCApp: App {
    @StateObject private var store = RcStore()
    @StateObject private var settings = AppSettingsStore()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            NavigationStack {
                HostsView()
            }
            .environmentObject(store)
            .environmentObject(settings)
            .preferredColorScheme(settings.colorScheme)
            .tint(PledTheme.accent)
            .background(PledTheme.background)
            .onOpenURL { url in
                store.handleIncomingURL(url)
            }
            .onChange(of: scenePhase) { _, newPhase in
                store.updateScenePhase(newPhase)
            }
            .sheet(item: $store.pendingPairing) { confirmation in
                NavigationStack {
                    PairView(initialConfirmation: confirmation)
                }
                .environmentObject(store)
                .environmentObject(settings)
                .preferredColorScheme(settings.colorScheme)
                .tint(PledTheme.accent)
            }
            .overlay(alignment: .top) {
                if let banner = store.errorBanner {
                    ErrorBannerView(message: banner) {
                        store.dismissError()
                    }
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .transition(.move(edge: .top).combined(with: .opacity))
                }
            }
            .animation(.easeOut(duration: 0.2), value: store.errorBanner != nil)
        }
    }
}

private struct ErrorBannerView: View {
    let message: String
    let onDismiss: () -> Void

    var body: some View {
        Button(action: onDismiss) {
            HStack(spacing: 8) {
                Circle()
                    .fill(PledTheme.red)
                    .frame(width: 6, height: 6)
                Text(message)
                    .font(.caption.weight(.medium))
                    .foregroundStyle(PledTheme.red)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .pledCard(fill: PledTheme.surfaceRaised, border: PledTheme.red.opacity(0.5), cornerRadius: PledRadii.md)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Dismiss error")
    }
}
