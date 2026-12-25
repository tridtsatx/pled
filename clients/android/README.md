# Pled Remote Control — Android (`sh.pled.rc`)

Native Jetpack Compose + Material 3 remote-control client for Pled Harness, backed by the Rust
UniFFI library `pled-harness-remote-ffi`.

## Architecture

- `app/src/main/java/sh/pled/rc/uniffi/` — Generated UniFFI Kotlin bindings (preserved in place;
  compiled directly via `sourceSets` in `app/build.gradle.kts`).
- `security/` — `KeyVaultFormat` (`[1B version][12B IV][AES-256-GCM ciphertext+tag]` with AAD
  binding) and `KeyVaultImpl` (`AndroidKeyStore` AES-256-GCM implementation of UniFFI `KeyVault`).
- `data/` — `DeepLinkParser` (strict `pled://pair/1/...` validator matching Rust `open_url.rs` and
  `pairing.rs`), `MarkdownParser`, `DiffParser`, `RcRepository`, `RcViewModel`, `PreferencesStore`.
- `service/` — `SessionMonitorService` (non-exported foreground service with `VISIBILITY_SECRET`
  lock-screen-safe notifications).
- `ui/` — Graphite Pled dark Material 3 theme and screens:
  - `HostsScreen` (multi-host `wss://` relay & `tcp://127.0.0.1:<port>` loopback hosts)
  - `PairScreen` (`FLAG_SECURE`, paste code, ZXing QR scan via `QrScanActivity`, confirmation sheet)
  - `SessionsScreen` (search, pull-to-refresh, create, clone/rename/archive/delete, lineage badge)
  - `ChatScreen` (keyed `LazyColumn`, load older history, safe Markdown + code copy, collapsible
    thinking/tool cards, diff tinting, per-message Copy / Branch from here / Branch before & edit,
    inline `PermissionCard` & `QuestionCard`)
  - `ComposerBar` (native IME, file/photo picker → chunked `uploadFile`, Interrupt, Model/Effort/Mode
    & Auth settings sheet)
  - `TasksSheet` (background tasks & subagent status)

## Building the Native Rust Library (`libpled_harness_remote_ffi.so`)

Android NDK is required to produce the `.so` loaded via JNA by the UniFFI bindings. Once the NDK
and `cargo-ndk` are installed, run from the repository root:

```sh
cargo ndk -t arm64-v8a -P 26 -o clients/android/app/src/main/jniLibs build -p pled-harness-remote-ffi --release
```

### JNA Packaging Note for On-Device APKs

This environment's offline Gradle cache contains `net.java.dev.jna:jna:5.17.0` (JAR), which is
sufficient for Kotlin compilation and JVM unit tests. When building an APK to run on an Android
device (with Maven Central reachable), switch the JNA dependency in `app/build.gradle.kts` to:

```kotlin
implementation("net.java.dev.jna:jna:5.17.0@aar")
```

so Android packages `libjnidispatch.so` for `arm64-v8a`.

## Compiling & Running Unit Tests

```sh
ANDROID_HOME=/home/hadvart/Android/Sdk gradle -p clients/android :app:compileDebugKotlin :app:testDebugUnitTest --offline
```

When `libpled_harness_remote_ffi.so` is not yet bundled (e.g., dev/preview builds without the NDK),
`RcRepository` catches `UnsatisfiedLinkError` and surfaces a clear setup notice instead of crashing.

## Release Signing

Release builds intentionally refuse to fall back to the debug keystore. Configure all four values
via environment variables (or `pled.release.*` Gradle/local properties) before running
`assembleRelease` or `bundleRelease`:

- `PLED_RELEASE_STORE_FILE` / `pled.release.storeFile`
- `PLED_RELEASE_STORE_PASSWORD` / `pled.release.storePassword`
- `PLED_RELEASE_KEY_ALIAS` / `pled.release.keyAlias`
- `PLED_RELEASE_KEY_PASSWORD` / `pled.release.keyPassword`

## Security Highlights

- `android:allowBackup="false"`, restrictive backup/data extraction rules, `usesCleartextTraffic="false"`
  (loopback `tcp://` runs inside Rust, not Android HTTP).
- `MainActivity` is the only exported component; `QrScanActivity` and `SessionMonitorService` are
  non-exported.
- `FLAG_SECURE` is enabled on `PairScreen` and `QrScanActivity`.
- `pled://pair/1/...` deep links (`VIEW`/`DEFAULT`/`BROWSABLE`) only pre-fill the pairing screen
  and confirmation sheet — pairing never runs automatically.
- Notifications use `NotificationCompat.VISIBILITY_SECRET` to avoid leaking host details, prompts,
  or paths onto the lock screen.
