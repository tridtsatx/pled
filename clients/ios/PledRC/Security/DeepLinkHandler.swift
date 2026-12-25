import Foundation

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

/// Validated pairing link parsed from `pled://pair/1/<base64url>`.
///
/// Never auto-pairs: populate this model into a confirmation sheet so the user
/// can verify the endpoint URL, expiry status, and host public key fingerprint.
public struct PendingPairingConfirmation: Identifiable, Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible {
    public let id: UUID
    /// Normalized `pled://pair/1/<code>` string passed to `RcEngine.pairHost`.
    /// Treated as a one-time secret and redacted from `description` / `debugDescription`.
    public let rawCode: String
    public let relayURL: String
    public let hostKeyHex: String
    /// Grouped uppercase hex representation of the host's 32-byte X25519 public key.
    public let hostFingerprint: String
    public let expiresAt: Date
    public let isLoopback: Bool

    public init(
        id: UUID = UUID(),
        rawCode: String,
        relayURL: String,
        hostKeyHex: String,
        hostFingerprint: String,
        expiresAt: Date,
        isLoopback: Bool
    ) {
        self.id = id
        self.rawCode = rawCode
        self.relayURL = relayURL
        self.hostKeyHex = hostKeyHex
        self.hostFingerprint = hostFingerprint
        self.expiresAt = expiresAt
        self.isLoopback = isLoopback
    }

    public func isExpired(at now: Date = Date()) -> Bool {
        now >= expiresAt
    }

    public var shortFingerprint: String {
        hostFingerprint.split(separator: " ").prefix(4).joined(separator: " ")
    }

    public var description: String {
        "PendingPairingConfirmation(relayURL: \(relayURL), fingerprint: \(shortFingerprint), expiresAt: \(expiresAt))"
    }

    public var debugDescription: String {
        "PendingPairingConfirmation(relayURL: \(relayURL), fingerprint: \(hostFingerprint), expiresAt: \(expiresAt), rawCode: [REDACTED])"
    }
}

/// Errors produced by `DeepLinkHandler`. Messages intentionally never echo the
/// raw pairing link because the embedded Noise PSK is a one-time secret.
public enum DeepLinkError: Error, Equatable, LocalizedError, Sendable {
    case notPledScheme
    case unsupportedKind(String)
    case malformedPairingCode
    case unsupportedRemoteURL

    public var errorDescription: String? {
        switch self {
        case .notPledScheme:
            return "Expected a pled:// link."
        case let .unsupportedKind(kind):
            return "Unsupported pled:// link type '\(kind)'."
        case .malformedPairingCode:
            return "The pairing code is invalid or incomplete."
        case .unsupportedRemoteURL:
            return "The pairing code contains an unacceptable host address."
        }
    }
}

/// Safe parser for `pled://pair/1/<base64url>` deep links and pasted pairing codes.
///
/// Mirrors `crates/pled-harness-remote-client/src/open_url.rs` and
/// `crates/pled-harness-remote-proto/src/pairing.rs`.
public enum DeepLinkHandler {
    public static let codePrefix = "pled://pair/1/"
    private static let keyLength = 32
    private static let fixedHeaderLength = 32 + 32 + 8 // host_key + secret + expires_at (i64 BE)
    private static let maxKindEchoChars = 24
    private static let maxRemoteURLChars = 256

    public static func parse(_ url: URL) throws -> PendingPairingConfirmation {
        try parse(url.absoluteString)
    }

    public static func parse(_ rawURL: String) throws -> PendingPairingConfirmation {
        let trimmed = rawURL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let schemeRange = trimmed.range(of: "://") else {
            throw DeepLinkError.notPledScheme
        }
        let scheme = String(trimmed[..<schemeRange.lowerBound])
        guard scheme.caseInsensitiveCompare("pled") == .orderedSame else {
            throw DeepLinkError.notPledScheme
        }

        let rest = trimmed[schemeRange.upperBound...]
        let delimiterIndex = rest.firstIndex(where: { $0 == "/" || $0 == "?" || $0 == "#" }) ?? rest.endIndex
        let kind = String(rest[..<delimiterIndex])
        guard kind.caseInsensitiveCompare("pair") == .orderedSame else {
            throw DeepLinkError.unsupportedKind(String(kind.prefix(maxKindEchoChars)))
        }

        let path = rest[delimiterIndex...]
        guard path.hasPrefix("/1/") else {
            throw DeepLinkError.malformedPairingCode
        }
        let afterVersion = path.dropFirst(3)
        let stopIndex = afterVersion.firstIndex(where: { $0 == "?" || $0 == "#" }) ?? afterVersion.endIndex
        var body = String(afterVersion[..<stopIndex])
        while body.hasSuffix("/") {
            body.removeLast()
        }
        guard !body.isEmpty, let payload = decodeBase64URLNoPad(body) else {
            throw DeepLinkError.malformedPairingCode
        }
        guard payload.count > fixedHeaderLength else {
            throw DeepLinkError.malformedPairingCode
        }

        let bytes = Array(payload)
        let hostKey = Array(bytes[0..<keyLength])
        // bytes[32..<64] is the one-time Noise PSK; never expose or log it.
        var expiresAtRaw: Int64 = 0
        for i in 0..<8 {
            expiresAtRaw = (expiresAtRaw << 8) | Int64(bytes[(keyLength * 2) + i])
        }
        let urlBytes = bytes[fixedHeaderLength...]
        guard let relayURL = String(bytes: urlBytes, encoding: .utf8), !relayURL.isEmpty else {
            throw DeepLinkError.malformedPairingCode
        }
        guard validateRemoteURL(relayURL) else {
            throw DeepLinkError.unsupportedRemoteURL
        }

        let hostKeyHex = hostKey.map { String(format: "%02x", $0) }.joined()
        let hostFingerprint = formatFingerprint(hostKey)
        let normalizedCode = codePrefix + body
        let isLoopback = relayURL.hasPrefix("tcp://") || relayURL.hasPrefix("ws://")

        return PendingPairingConfirmation(
            rawCode: normalizedCode,
            relayURL: relayURL,
            hostKeyHex: hostKeyHex,
            hostFingerprint: hostFingerprint,
            expiresAt: Date(timeIntervalSince1970: TimeInterval(expiresAtRaw)),
            isLoopback: isLoopback
        )
    }

    public static func validateRemoteURL(_ url: String) -> Bool {
        guard !url.isEmpty, url.count <= maxRemoteURLChars else { return false }
        guard !url.unicodeScalars.contains(where: { CharacterSet.whitespacesAndNewlines.contains($0) || CharacterSet.controlCharacters.contains($0) }) else {
            return false
        }
        guard !url.contains("\\") else { return false }

        if url.hasPrefix("tcp://") {
            let rest = String(url.dropFirst(6))
            guard !rest.contains(where: { "/?#@".contains($0) }) else { return false }
            let portString: String
            if rest.hasPrefix("[::1]:") {
                portString = String(rest.dropFirst(6))
            } else if rest.hasPrefix("127.0.0.1:") {
                portString = String(rest.dropFirst(10))
            } else if rest.hasPrefix("localhost:") {
                portString = String(rest.dropFirst(10))
            } else {
                return false
            }
            return isValidPort(portString)
        }

        let secure: Bool
        let rest: String
        if url.hasPrefix("wss://") {
            secure = true
            rest = String(url.dropFirst(6))
        } else if url.hasPrefix("ws://") {
            secure = false
            rest = String(url.dropFirst(5))
        } else {
            return false
        }

        guard !rest.contains(where: { "?#@".contains($0) }) else { return false }
        let authority = rest.split(separator: "/", maxSplits: 1, omittingEmptySubsequences: false).first.map(String.init) ?? ""
        guard !authority.isEmpty else { return false }

        let host: String
        let bracketedIPv6: Bool
        if authority.hasPrefix("[") {
            guard let closeIdx = authority.firstIndex(of: "]") else { return false }
            let inner = String(authority[authority.index(after: authority.startIndex)..<closeIdx])
            let tail = authority[authority.index(after: closeIdx)...]
            if tail.hasPrefix(":") {
                guard isValidPort(String(tail.dropFirst())) else { return false }
            } else if !tail.isEmpty {
                return false
            }
            guard isValidIPv6Address(inner) else { return false }
            host = inner
            bracketedIPv6 = true
        } else {
            guard !authority.contains("[") && !authority.contains("]") else { return false }
            if let colon = authority.lastIndex(of: ":") {
                let port = String(authority[authority.index(after: colon)...])
                guard isValidPort(port) else { return false }
                host = String(authority[..<colon])
            } else {
                host = authority
            }
            guard !host.isEmpty, !host.contains(":"), isValidDNSOrIPv4Host(host) else { return false }
            bracketedIPv6 = false
        }

        if !secure {
            if bracketedIPv6 {
                return host == "::1"
            }
            return host == "localhost" || host == "127.0.0.1"
        }

        return true
    }

    private static func decodeBase64URLNoPad(_ input: String) -> Data? {
        guard !input.isEmpty else { return nil }
        for scalar in input.unicodeScalars {
            let isAllowed = (scalar.value >= 65 && scalar.value <= 90)   // A-Z
                || (scalar.value >= 97 && scalar.value <= 122)          // a-z
                || (scalar.value >= 48 && scalar.value <= 57)           // 0-9
                || scalar == "-" || scalar == "_"
            if !isAllowed { return nil }
        }
        if input.count % 4 == 1 { return nil }
        var standard = input
            .replacingOccurrences(of: "-", with: "+")
            .replacingOccurrences(of: "_", with: "/")
        let remainder = standard.count % 4
        if remainder != 0 {
            standard += String(repeating: "=", count: 4 - remainder)
        }
        return Data(base64Encoded: standard)
    }

    private static func isValidPort(_ raw: String) -> Bool {
        guard !raw.isEmpty, raw.allSatisfy({ $0.isASCII && $0.isNumber }), let port = UInt16(raw) else {
            return false
        }
        return port > 0
    }

    private static func isValidDNSOrIPv4Host(_ host: String) -> Bool {
        guard !host.hasPrefix("."), !host.hasSuffix("."), !host.contains("..") else { return false }
        return host.utf8.allSatisfy { byte in
            (byte >= 65 && byte <= 90)
                || (byte >= 97 && byte <= 122)
                || (byte >= 48 && byte <= 57)
                || byte == 45 // '-'
                || byte == 46 // '.'
        }
    }

    private static func isValidIPv6Address(_ address: String) -> Bool {
        var addr = in6_addr()
        return address.withCString { cStr in
            inet_pton(AF_INET6, cStr, &addr) == 1
        }
    }

    private static func formatFingerprint(_ bytes: [UInt8]) -> String {
        var groups: [String] = []
        groups.reserveCapacity((bytes.count + 1) / 2)
        var i = 0
        while i < bytes.count {
            if i + 1 < bytes.count {
                groups.append(String(format: "%02X%02X", bytes[i], bytes[i + 1]))
            } else {
                groups.append(String(format: "%02X", bytes[i]))
            }
            i += 2
        }
        return groups.joined(separator: " ")
    }
}
