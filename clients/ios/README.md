# Pled RC — Native iOS Remote Control

Native SwiftUI client (iOS 17+) for pairing with and controlling Pled desktop hosts over `wss://` relays or local `tcp://127.0.0.1:<port>` loopback daemons via UniFFI (`pled-harness-remote-ffi`).

## Prerequisites (macOS)

- Xcode 16+ with iOS 17+ SDK and Command Line Tools
- Rust toolchain (`rustup`) with iOS targets installed:
  ```bash
  rustup target add aarch64-apple-ios aarch64-apple-ios-sim
  ```
  *(Optional for Intel Mac simulators: `rustup target add x86_64-apple-ios`)*
- [XcodeGen](https://github.com/yonaskolb/XcodeGen) (`brew install xcodegen`)

## 1. Build the XCFramework & Bindings

From the repository root (or `clients/ios`):

```bash
clients/ios/scripts/build-xcframework.sh
```

This script:
1. Builds `pled-harness-remote-ffi` in `--release` mode for `aarch64-apple-ios` and `aarch64-apple-ios-sim` (set `INCLUDE_X86_64_SIM=1` to lipo in `x86_64-apple-ios`).
2. Regenerates Swift bindings (`pled_harness_remote_ffi.swift`, `pled_harness_remote_ffiFFI.h`, `pled_harness_remote_ffiFFI.modulemap`) into `clients/ios/PledRC/Generated/`.
3. Assembles `clients/ios/PledRCFFI.xcframework` with `module.modulemap` headers for both device and simulator slices.

## 2. Generate the Xcode Project & Open

```bash
cd clients/ios
xcodegen generate
open PledRC.xcodeproj
```

Select your Apple Developer Team under **Signing & Capabilities** for the `PledRC` target, then choose an iOS 17+ Simulator or connected device and press **Run** (`⌘R`).

### Running Unit Tests

In Xcode press `⌘U`, or from the command line:

```bash
cd clients/ios
xcodebuild test \
  -project PledRC.xcodeproj \
  -scheme PledRC \
  -destination 'platform=iOS Simulator,name=iPhone 16'
```

*(You can also consume the library via `Package.swift` after `PledRCFFI.xcframework` is built.)*

## 3. Capabilities & Archiving

- **Keychain:** Host identity keys are encrypted at rest by `KeychainVault` using a 256-bit `CryptoKit.AES.GCM` master key stored with `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` (never synced to iCloud). Enable **Keychain Sharing** only if sharing paired hosts with future app extensions.
- **URL Scheme:** `pled://pair/1/...` deep links route to `DeepLinkHandler` and always present a confirmation sheet showing the relay/endpoint URL, expiry status, and host public key fingerprint before pairing.
- **Notifications:** Local alerts via `UNUserNotificationCenter` notify when permission requests or questions arrive while the app is backgrounded without exposing sensitive command contents. For remote push wakeups, enable **Push Notifications** and **Background Modes → Remote notifications** in Signing & Capabilities once a relay push backend is configured.
- **Static XCFramework:** `PledRCFFI.xcframework` is a static library (`embed: false` in `project.yml`) so it links directly into the app binary for App Store / TestFlight archiving.

## Architecture Overview

- `PledRC/Generated/` — UniFFI Swift bindings & C headers (do not hand-edit)
- `PledRC/Security/` — `KeychainVault` (`KeyVault` conformance) and `DeepLinkHandler`
- `PledRC/Services/` — `RcStore` (`@MainActor` state + background FFI executor + `RcEventListener` bridge), `NotificationManager`, `MarkdownParser`, `DiffParser`
- `PledRC/App/` — `PledRCApp` (`@main`, `.onOpenURL` routing) and Graphite `Theme`
- `PledRC/Views/` — Hosts, Pairing & QR scanner, Sessions (search, create, swipe actions, branch lineage), Chat transcript & native Markdown/tool/diff rows, Permission & Question cards, Composer (PhotosPicker, fileImporter, Interrupt, Model/Effort/Mode & Auth sheet), Tasks sheet
- `PledRCTests/` — XCTest coverage for `DeepLinkHandler`, `MarkdownParser`, and `DiffParser`
