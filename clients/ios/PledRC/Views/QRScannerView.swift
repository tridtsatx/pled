import AVFoundation
import SwiftUI

#if canImport(UIKit)
import UIKit
#endif

/// AVFoundation QR scanner with graceful simulator and camera-permission fallbacks.
struct QRScannerView: View {
    let onCodeScanned: (String) -> Void
    @Environment(\.dismiss) private var dismiss

    @State private var authorizationStatus: AVAuthorizationStatus = AVCaptureDevice.authorizationStatus(for: .video)
    @State private var cameraUnavailableReason: String?

    var body: some View {
        ZStack {
            PledTheme.background.ignoresSafeArea()

            #if targetEnvironment(simulator)
            fallbackCard(
                icon: "camera.viewfinder",
                title: "Camera Unavailable on Simulator",
                message: "Paste a pled://pair/1/... pairing code manually in the previous screen."
            )
            #else
            switch authorizationStatus {
            case .authorized:
                if let reason = cameraUnavailableReason {
                    fallbackCard(
                        icon: "video.slash",
                        title: "Camera Error",
                        message: reason
                    )
                } else {
                    ZStack {
                        CameraPreviewController(
                            onCodeScanned: { code in
                                onCodeScanned(code)
                                dismiss()
                            },
                            onFailure: { reason in
                                cameraUnavailableReason = reason
                            }
                        )
                        .ignoresSafeArea()

                        scannerReticle
                    }
                }
            case .notDetermined:
                fallbackCard(
                    icon: "camera",
                    title: "Camera Access Needed",
                    message: "Allow camera access to scan your desktop host's pairing QR code.",
                    actionTitle: "Allow Camera"
                ) {
                    Task {
                        let granted = await AVCaptureDevice.requestAccess(for: .video)
                        authorizationStatus = granted ? .authorized : .denied
                    }
                }
            case .denied, .restricted:
                fallbackCard(
                    icon: "camera.badge.ellipsis",
                    title: "Camera Permission Denied",
                    message: "Enable camera access in Settings or paste the pairing code manually.",
                    actionTitle: "Open Settings"
                ) {
                    #if canImport(UIKit)
                    if let url = URL(string: UIApplication.openSettingsURLString) {
                        UIApplication.shared.open(url)
                    }
                    #endif
                }
            @unknown default:
                fallbackCard(
                    icon: "camera.viewfinder",
                    title: "Camera Unavailable",
                    message: "Paste the pairing code manually."
                )
            }
            #endif
        }
        .navigationTitle("Scan Pairing QR")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button("Close") {
                    dismiss()
                }
            }
        }
        .task {
            if authorizationStatus == .notDetermined {
                #if !targetEnvironment(simulator)
                let granted = await AVCaptureDevice.requestAccess(for: .video)
                authorizationStatus = granted ? .authorized : .denied
                #endif
            }
        }
    }

    private var scannerReticle: some View {
        VStack(spacing: 18) {
            RoundedRectangle(cornerRadius: PledRadii.lg, style: .continuous)
                .strokeBorder(PledTheme.accent, lineWidth: 2)
                .frame(width: 240, height: 240)
                .background(Color.clear)

            Text("Point camera at the Pled pairing QR code")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(PledTheme.strong)
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .pledCard(fill: PledTheme.surface.opacity(0.92), border: PledTheme.line, cornerRadius: PledRadii.sm)
        }
    }

    private func fallbackCard(
        icon: String,
        title: String,
        message: String,
        actionTitle: String? = nil,
        action: (() -> Void)? = nil
    ) -> some View {
        VStack(spacing: 14) {
            Image(systemName: icon)
                .font(.system(size: 38))
                .foregroundStyle(PledTheme.dim)
            Text(title)
                .font(.headline)
                .foregroundStyle(PledTheme.strong)
            Text(message)
                .font(.subheadline)
                .foregroundStyle(PledTheme.dim)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 20)
            if let actionTitle, let action {
                Button(actionTitle, action: action)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(PledTheme.onAccent)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 9)
                    .background(PledTheme.accent)
                    .clipShape(RoundedRectangle(cornerRadius: PledRadii.md, style: .continuous))
                    .padding(.top, 4)
            }
        }
        .padding(24)
        .pledCard(fill: PledTheme.surface, border: PledTheme.line, cornerRadius: PledRadii.md)
        .padding(24)
    }
}

#if canImport(UIKit) && !targetEnvironment(simulator)
private struct CameraPreviewController: UIViewControllerRepresentable {
    let onCodeScanned: (String) -> Void
    let onFailure: (String) -> Void

    func makeUIViewController(context: Context) -> ScannerViewController {
        let controller = ScannerViewController()
        controller.onCodeScanned = onCodeScanned
        controller.onFailure = onFailure
        return controller
    }

    func updateUIViewController(_ uiViewController: ScannerViewController, context: Context) {}
}

private final class ScannerViewController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    var onCodeScanned: ((String) -> Void)?
    var onFailure: ((String) -> Void)?

    private let captureSession = AVCaptureSession()
    private let sessionQueue = DispatchQueue(label: "app.pled.rc.qr-session")
    private var previewLayer: AVCaptureVideoPreviewLayer?
    private var didEmit = false

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        configureSession()
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        previewLayer?.frame = view.bounds
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        sessionQueue.async { [weak self] in
            guard let self, !self.captureSession.isRunning else { return }
            self.captureSession.startRunning()
        }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        sessionQueue.async { [weak self] in
            guard let self, self.captureSession.isRunning else { return }
            self.captureSession.stopRunning()
        }
    }

    private func configureSession() {
        guard let device = AVCaptureDevice.default(for: .video) else {
            onFailure?("No video capture device was found.")
            return
        }

        do {
            let input = try AVCaptureDeviceInput(device: device)
            guard captureSession.canAddInput(input) else {
                onFailure?("Unable to attach camera input.")
                return
            }
            captureSession.addInput(input)

            let output = AVCaptureMetadataOutput()
            guard captureSession.canAddOutput(output) else {
                onFailure?("Unable to configure QR metadata output.")
                return
            }
            captureSession.addOutput(output)
            output.setMetadataObjectsDelegate(self, queue: .main)
            output.metadataObjectTypes = [.qr]

            let layer = AVCaptureVideoPreviewLayer(session: captureSession)
            layer.videoGravity = .resizeAspectFill
            layer.frame = view.bounds
            view.layer.addSublayer(layer)
            previewLayer = layer
        } catch {
            onFailure?("Failed to start camera: \(error.localizedDescription)")
        }
    }

    func metadataOutput(
        _ output: AVCaptureMetadataOutput,
        didOutput metadataObjects: [AVMetadataObject],
        from connection: AVCaptureConnection
    ) {
        guard !didEmit,
              let object = metadataObjects.first as? AVMetadataMachineReadableCodeObject,
              object.type == .qr,
              let value = object.stringValue,
              !value.isEmpty
        else {
            return
        }
        didEmit = true
        sessionQueue.async { [weak self] in
            self?.captureSession.stopRunning()
        }
        onCodeScanned?(value)
    }
}
#endif
