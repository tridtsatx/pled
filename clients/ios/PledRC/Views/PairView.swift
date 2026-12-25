import SwiftUI

struct PairView: View {
    @EnvironmentObject private var store: RcStore
    @Environment(\.dismiss) private var dismiss

    let initialConfirmation: PendingPairingConfirmation?
    var onPaired: (() -> Void)?

    @State private var codeInput: String = ""
    @State private var deviceName: String = ""
    @State private var label: String = ""
    @State private var confirmation: PendingPairingConfirmation?
    @State private var parseError: String?
    @State private var showScanner = false

    init(
        initialConfirmation: PendingPairingConfirmation?,
        onPaired: (() -> Void)? = nil
    ) {
        self.initialConfirmation = initialConfirmation
        self.onPaired = onPaired
        _confirmation = State(initialValue: initialConfirmation)
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 16) {
                if let confirmation {
                    confirmationStep(confirmation)
                } else {
                    inputStep
                }
            }
            .padding(16)
        }
        .background(PledTheme.background.ignoresSafeArea())
        .navigationTitle(confirmation == nil ? "Pair Host" : "Confirm Host")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Cancel") {
                    if initialConfirmation != nil {
                        store.clearPendingPairing()
                    }
                    dismiss()
                }
            }
        }
        .sheet(isPresented: $showScanner) {
            NavigationStack {
                QRScannerView { scanned in
                    codeInput = scanned
                    reviewCode()
                }
            }
            .tint(PledTheme.accent)
        }
        .onAppear {
            if deviceName.isEmpty {
                deviceName = store.defaultDeviceName
            }
        }
    }

    private var inputStep: some View {
        let isEmpty = codeInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return VStack(alignment: .leading, spacing: 14) {
            Button {
                showScanner = true
            } label: {
                HStack {
                    Image(systemName: "qrcode.viewfinder")
                        .font(.body)
                    Text("Scan Pairing QR Code")
                        .font(.subheadline.weight(.semibold))
                    Spacer()
                    Image(systemName: "chevron.right")
                        .font(.caption)
                }
                .foregroundStyle(PledTheme.onAccent)
                .padding(12)
                .background(PledTheme.accent)
                .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("Pairing Code")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(PledTheme.dim)

                TextEditor(text: $codeInput)
                    .font(.footnote.monospaced())
                    .foregroundStyle(PledTheme.strong)
                    .scrollContentBackground(.hidden)
                    .frame(minHeight: 100)
                    .padding(8)
                    .pledCard(fill: PledTheme.surface2, border: PledTheme.line, cornerRadius: PledRadii.sm)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)

                Text("Accepts pled://pair/1/... links for wss:// relays or local tcp://127.0.0.1:<port> loopback daemons.")
                    .font(.caption2)
                    .foregroundStyle(PledTheme.faint)
            }

            identityFields

            if let parseError {
                Text(parseError)
                    .font(.caption)
                    .foregroundStyle(PledTheme.red)
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .pledCard(fill: PledTheme.redSoft, border: PledTheme.red.opacity(0.4), cornerRadius: PledRadii.md)
            }

            Button {
                reviewCode()
            } label: {
                Text("Review Host Fingerprint")
                    .font(.subheadline.weight(.semibold))
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 11)
                    .foregroundStyle(isEmpty ? PledTheme.faint : PledTheme.onAccent)
                    .background(isEmpty ? PledTheme.surface : PledTheme.accent)
                    .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous)
                            .strokeBorder(isEmpty ? PledTheme.line : Color.clear, lineWidth: 1)
                    )
            }
            .disabled(isEmpty)
        }
    }

    private func confirmationStep(_ pending: PendingPairingConfirmation) -> some View {
        let expired = pending.isExpired()
        let disabled = expired || store.isBusy

        return VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Label(
                        pending.isLoopback ? "Local Loopback Host" : "Remote Relay Host",
                        systemImage: pending.isLoopback ? "network" : "lock.shield"
                    )
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(pending.isLoopback ? PledTheme.yellow : PledTheme.green)

                    Spacer()

                    if expired {
                        Text("Expired")
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(PledTheme.red)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(PledTheme.redSoft)
                            .clipShape(RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: PledRadii.sm, style: .continuous)
                                    .strokeBorder(PledTheme.red.opacity(0.32), lineWidth: 1)
                            )
                    } else {
                        Text("Expires \(pending.expiresAt, style: .relative)")
                            .font(.caption2)
                            .foregroundStyle(PledTheme.faint)
                    }
                }

                Divider().overlay(PledTheme.line)

                VStack(alignment: .leading, spacing: 4) {
                    Text("Endpoint")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(PledTheme.dim)
                    Text(pending.relayURL)
                        .font(.footnote.monospaced())
                        .foregroundStyle(PledTheme.strong)
                        .textSelection(.enabled)
                }

                VStack(alignment: .leading, spacing: 4) {
                    Text("Host Public Key Fingerprint (X25519)")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(PledTheme.dim)
                    Text(pending.hostFingerprint)
                        .font(.caption.monospaced())
                        .foregroundStyle(PledTheme.accentText)
                        .textSelection(.enabled)
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .pledCard(fill: PledTheme.sidebar, border: PledTheme.line, cornerRadius: PledRadii.sm)
                }

                Text("Verify this address and fingerprint match the desktop host before confirming. Pairing never happens automatically.")
                    .font(.caption)
                    .foregroundStyle(PledTheme.foreground)
            }
            .padding(12)
            .pledCard(
                fill: PledTheme.surface,
                border: expired ? PledTheme.red.opacity(0.45) : PledTheme.lineStrong,
                cornerRadius: PledRadii.md
            )

            identityFields

            HStack(spacing: 10) {
                if initialConfirmation == nil {
                    Button("Back") {
                        confirmation = nil
                    }
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(PledTheme.foreground)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 11)
                    .background(PledTheme.raised)
                    .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous)
                            .strokeBorder(PledTheme.lineStrong, lineWidth: 1)
                    )
                }

                Button {
                    Task {
                        let ok = await store.pairHost(
                            code: pending.rawCode,
                            deviceName: deviceName,
                            label: label
                        )
                        if ok {
                            dismiss()
                            onPaired?()
                        }
                    }
                } label: {
                    HStack {
                        if store.isBusy {
                            PledBrailleSpinner(color: PledTheme.faint, size: 13, live: true)
                        }
                        Text(store.isBusy ? "Pairing..." : "Pair & Connect")
                            .font(.subheadline.weight(.semibold))
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 11)
                    .foregroundStyle(disabled ? PledTheme.faint : PledTheme.onAccent)
                    .background(disabled ? PledTheme.surface : PledTheme.accent)
                    .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous)
                            .strokeBorder(disabled ? PledTheme.line : Color.clear, lineWidth: 1)
                    )
                }
                .disabled(disabled)
            }
        }
    }

    private var identityFields: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Device Name")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(PledTheme.dim)
                TextField("e.g. Alex's iPhone", text: $deviceName)
                    .font(.subheadline)
                    .foregroundStyle(PledTheme.strong)
                    .padding(9)
                    .pledCard(fill: PledTheme.surface2, border: PledTheme.line, cornerRadius: PledRadii.sm)
            }

            VStack(alignment: .leading, spacing: 4) {
                Text("Host Label (optional)")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(PledTheme.dim)
                TextField("e.g. studio-mac", text: $label)
                    .font(.subheadline)
                    .foregroundStyle(PledTheme.strong)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .padding(9)
                    .pledCard(fill: PledTheme.surface2, border: PledTheme.line, cornerRadius: PledRadii.sm)
            }
        }
    }

    private func reviewCode() {
        parseError = nil
        do {
            confirmation = try DeepLinkHandler.parse(codeInput)
        } catch {
            parseError = error.localizedDescription
        }
    }
}
