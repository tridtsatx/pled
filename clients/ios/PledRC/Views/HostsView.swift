import SwiftUI

struct HostsView: View {
    @EnvironmentObject private var store: RcStore
    @EnvironmentObject private var settings: AppSettingsStore
    @State private var showPairSheet = false
    @State private var showAppSettings = false
    @State private var hostPendingDelete: RcHostInfo?
    @State private var navigateToSessions = false

    var body: some View {
        ScrollView {
            VStack(spacing: 14) {
                connectionBanner

                if store.hosts.isEmpty {
                    emptyState
                } else {
                    VStack(spacing: 10) {
                        ForEach(store.hosts, id: \.name) { host in
                            hostRow(host)
                        }
                    }
                }
            }
            .padding(16)
        }
        .background(PledTheme.background.ignoresSafeArea())
        .navigationTitle("Hosts")
        .navigationBarTitleDisplayMode(.large)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button {
                    showAppSettings = true
                } label: {
                    Image(systemName: "gearshape")
                }
                .accessibilityLabel("App Settings")

                Button {
                    showPairSheet = true
                } label: {
                    Label("Pair Host", systemImage: "plus")
                }
                .accessibilityLabel("Pair Host")
            }
        }
        .refreshable {
            await store.loadHosts()
        }
        .navigationDestination(isPresented: $navigateToSessions) {
            SessionListView()
        }
        .sheet(isPresented: $showAppSettings) {
            NavigationStack {
                AppSettingsView()
            }
            .environmentObject(settings)
            .preferredColorScheme(settings.colorScheme)
            .tint(PledTheme.accent)
        }
        .sheet(isPresented: $showPairSheet) {
            NavigationStack {
                PairView(initialConfirmation: nil) {
                    navigateToSessions = true
                }
            }
            .environmentObject(store)
            .environmentObject(settings)
            .preferredColorScheme(settings.colorScheme)
            .tint(PledTheme.accent)
        }
        .confirmationDialog(
            "Remove paired host?",
            isPresented: Binding(
                get: { hostPendingDelete != nil },
                set: { if !$0 { hostPendingDelete = nil } }
            ),
            titleVisibility: .visible
        ) {
            if let host = hostPendingDelete {
                Button("Remove \(host.displayName)", role: .destructive) {
                    Task {
                        await store.removeHost(host.name)
                        hostPendingDelete = nil
                    }
                }
            }
            Button("Cancel", role: .cancel) {
                hostPendingDelete = nil
            }
        } message: {
            Text("This deletes the stored pairing credentials for this host from this device.")
        }
    }

    private var connectionBanner: some View {
        HStack(spacing: 12) {
            Circle()
                .fill(statusColor)
                .frame(width: 8, height: 8)

            VStack(alignment: .leading, spacing: 2) {
                Text(store.connectionState.statusLabel)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(PledTheme.strong)
                if let activeHost = store.activeHostDisplayName, store.connectionState.isConnected {
                    Text("Ready to open sessions on \(activeHost)")
                        .font(.caption)
                        .foregroundStyle(PledTheme.dim)
                }
            }

            Spacer()

            if store.isBusy {
                PledBrailleSpinner(color: PledTheme.dim, size: 14, live: true)
            } else if store.connectionState.isConnected {
                Button("Sessions") {
                    navigateToSessions = true
                }
                .font(.caption.weight(.semibold))
                .foregroundStyle(PledTheme.onAccent)
                .padding(.horizontal, 11)
                .padding(.vertical, 6)
                .background(PledTheme.accent)
                .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
            }
        }
        .padding(12)
        .pledCard(fill: PledTheme.surface, border: PledTheme.line, cornerRadius: PledRadii.md)
    }

    private var emptyState: some View {
        VStack(spacing: 14) {
            PledMarkView(size: 48)
            Text("No Paired Hosts")
                .font(.headline)
                .foregroundStyle(PledTheme.strong)
            Text("Scan a pairing QR code or paste a pled://pair/1/... link from your desktop daemon or local loopback server.")
                .font(.subheadline)
                .foregroundStyle(PledTheme.dim)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 12)
            Button {
                showPairSheet = true
            } label: {
                Label("Pair Host", systemImage: "qrcode.viewfinder")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(PledTheme.onAccent)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 9)
                    .background(PledTheme.accent)
                    .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
            }
            .padding(.top, 4)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 40)
        .padding(.horizontal, 20)
        .pledCard(fill: PledTheme.surface, border: PledTheme.line, cornerRadius: PledRadii.md)
    }

    private func hostRow(_ host: RcHostInfo) -> some View {
        let isActive = (store.activeHostName == host.name)
        let isConnected = isActive && store.connectionState.isConnected
        let isLoopback = host.relayUrl.hasPrefix("tcp://") || host.relayUrl.hasPrefix("ws://")

        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: isLoopback ? "network" : "desktopcomputer")
                    .font(.body)
                    .foregroundStyle(isConnected ? PledTheme.green : PledTheme.dim)
                    .frame(width: 24, height: 24)

                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 8) {
                        Text(host.displayName)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(PledTheme.strong)
                        if let secondary = host.secondaryMachineLabel {
                            Text(secondary)
                                .font(.caption2.monospaced())
                                .foregroundStyle(PledTheme.faint)
                        }
                        transportBadge(isLoopback: isLoopback)
                    }

                    Text(host.relayUrl)
                        .font(.caption.monospaced())
                        .foregroundStyle(PledTheme.foreground)
                        .lineLimit(1)
                        .truncationMode(.middle)

                    HStack(spacing: 10) {
                        Text("Device: \(host.deviceName)")
                        Text("Room: \(host.roomId.prefix(8))")
                            .monospaced()
                    }
                    .font(.caption2)
                    .foregroundStyle(PledTheme.faint)
                }

                Spacer()

                if isActive {
                    statusChip(connected: isConnected)
                }
            }

            HStack(spacing: 8) {
                if isConnected {
                    Button {
                        navigateToSessions = true
                    } label: {
                        Label("Open Sessions", systemImage: "bubble.left.and.bubble.right")
                            .font(.caption.weight(.semibold))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 8)
                            .foregroundStyle(PledTheme.onAccent)
                            .background(PledTheme.accent)
                            .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                    }

                    Button {
                        Task { await store.disconnect() }
                    } label: {
                        Text("Disconnect")
                            .font(.caption.weight(.medium))
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .foregroundStyle(PledTheme.foreground)
                            .background(PledTheme.raised)
                            .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous)
                                    .strokeBorder(PledTheme.lineStrong, lineWidth: 1)
                            )
                    }
                } else {
                    Button {
                        Task {
                            await store.connectHost(host.name)
                            if store.connectionState.isConnected {
                                navigateToSessions = true
                            }
                        }
                    } label: {
                        Label("Connect", systemImage: "bolt.horizontal.fill")
                            .font(.caption.weight(.semibold))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 8)
                            .foregroundStyle(PledTheme.onAccent)
                            .background(PledTheme.accent)
                            .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                    }
                    .disabled(store.isBusy)
                }

                Button(role: .destructive) {
                    hostPendingDelete = host
                } label: {
                    Image(systemName: "trash")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(PledTheme.red)
                        .padding(8)
                        .background(PledTheme.redSoft)
                        .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous)
                                .strokeBorder(PledTheme.red.opacity(0.32), lineWidth: 1)
                        )
                }
                .accessibilityLabel("Delete \(host.displayName)")
            }
        }
        .padding(12)
        .pledCard(
            fill: isConnected ? PledTheme.surface2 : PledTheme.surface,
            border: isConnected ? PledTheme.lineStrong : PledTheme.line,
            cornerRadius: PledRadii.md
        )
        .contextMenu {
            if isConnected {
                Button("Open Sessions", systemImage: "bubble.left.and.bubble.right") {
                    navigateToSessions = true
                }
                Button("Disconnect", systemImage: "xmark.circle") {
                    Task { await store.disconnect() }
                }
            } else {
                Button("Connect", systemImage: "bolt.horizontal.fill") {
                    Task {
                        await store.connectHost(host.name)
                        if store.connectionState.isConnected {
                            navigateToSessions = true
                        }
                    }
                }
            }
            Divider()
            Button("Delete Host", systemImage: "trash", role: .destructive) {
                hostPendingDelete = host
            }
        }
    }

    private func transportBadge(isLoopback: Bool) -> some View {
        Text(isLoopback ? "Loopback" : "Relay")
            .font(.caption2.weight(.medium))
            .foregroundStyle(isLoopback ? PledTheme.yellow : PledTheme.dim)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(isLoopback ? PledTheme.yellowSoft : PledTheme.surface2)
            .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                    .strokeBorder(isLoopback ? PledTheme.yellow.opacity(0.32) : PledTheme.line, lineWidth: 1)
            )
    }

    private func statusChip(connected: Bool) -> some View {
        let color = connected ? PledTheme.green : PledTheme.yellow
        let fill = connected ? PledTheme.greenSoft : PledTheme.yellowSoft
        return HStack(spacing: 5) {
            Circle()
                .fill(color)
                .frame(width: 5, height: 5)
            Text(connected ? "Live" : "Sync")
                .font(.caption2.weight(.semibold))
                .foregroundStyle(color)
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        .background(fill)
        .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                .strokeBorder(color.opacity(0.32), lineWidth: 1)
        )
    }

    private var statusColor: Color {
        switch store.connectionState {
        case .connected:
            return PledTheme.green
        case .connecting, .reconnecting:
            return PledTheme.yellow
        case .disconnected:
            return PledTheme.faint
        }
    }
}
