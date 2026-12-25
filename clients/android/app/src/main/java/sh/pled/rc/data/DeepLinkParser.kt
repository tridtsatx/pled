package sh.pled.rc.data

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CodingErrorAction
import java.security.MessageDigest
import java.util.Base64

/**
 * Pure Kotlin validator and metadata extractor for `pled://pair/1/...` links and pairing codes.
 *
 * Mirrors `crates/pled-harness-remote-client/src/open_url.rs` and
 * `crates/pled-harness-remote-proto/src/pairing.rs` + `url.rs`.
 * Error messages intentionally never echo the pairing code because it contains a one-time PSK.
 */
object DeepLinkParser {
    const val CODE_PREFIX = "pled://pair/1/"
    private const val KEY_LEN = 32
    private const val FIXED_BYTES = KEY_LEN * 2 + 8
    private const val MAX_REMOTE_URL_CHARS = 512

    enum class EndpointKind {
        SECURE_RELAY,
        LOOPBACK_WS,
        LOOPBACK_TCP,
    }

    data class ParsedPairing(
        val canonicalCode: String,
        val endpoint: String,
        val endpointKind: EndpointKind,
        val hostKeyFingerprint: String,
        val expiresAtEpochSeconds: Long,
    ) {
        fun isExpired(nowEpochSeconds: Long): Boolean = nowEpochSeconds >= expiresAtEpochSeconds
    }

    sealed class ParseResult {
        data class Valid(val pairing: ParsedPairing) : ParseResult()
        data class Invalid(val reason: String) : ParseResult()
    }

    /**
     * Parses a deep-link URL or pasted pairing code without ever initiating pairing.
     * Scheme and `pair` host are case-insensitive; optional `?query`, `#fragment`, and trailing `/`
     * are stripped to produce the canonical `pled://pair/1/<body>` code expected by Rust.
     */
    fun parse(rawInput: String?): ParseResult {
        val trimmed = rawInput?.trim().orEmpty()
        if (trimmed.isEmpty()) {
            return ParseResult.Invalid("Pairing code is empty.")
        }
        val schemeSep = trimmed.indexOf("://")
        if (schemeSep <= 0) {
            return ParseResult.Invalid("Not a pled:// pairing link.")
        }
        val scheme = trimmed.substring(0, schemeSep)
        if (!scheme.equals("pled", ignoreCase = true)) {
            return ParseResult.Invalid("Link scheme must be pled://.")
        }
        val rest = trimmed.substring(schemeSep + 3)
        val delimIndex = rest.indexOfFirst { it == '/' || it == '?' || it == '#' }
            .let { if (it < 0) rest.length else it }
        val hostKind = rest.substring(0, delimIndex)
        if (!hostKind.equals("pair", ignoreCase = true)) {
            val safeKind = hostKind.take(24)
            return ParseResult.Invalid("Unsupported pled:// link kind: $safeKind.")
        }
        val path = rest.substring(delimIndex)
        if (!path.startsWith("/1/")) {
            return ParseResult.Invalid("Unsupported or malformed pairing code version.")
        }
        val body = path.substring(3)
            .substringBefore('?')
            .substringBefore('#')
            .trimEnd('/')
        if (body.isEmpty()) {
            return ParseResult.Invalid("Pairing code body is missing.")
        }
        if (body.any { it.isWhitespace() || it.isISOControl() || it == '=' }) {
            return ParseResult.Invalid("Pairing code is damaged.")
        }

        val decoded = try {
            Base64.getUrlDecoder().decode(body)
        } catch (_: IllegalArgumentException) {
            return ParseResult.Invalid("Pairing code is damaged.")
        }

        return try {
            if (decoded.size <= FIXED_BYTES) {
                return ParseResult.Invalid("Pairing code is too short.")
            }
            val hostKey = decoded.copyOfRange(0, KEY_LEN)
            val expiresAt = ByteBuffer.wrap(decoded, KEY_LEN * 2, 8)
                .order(ByteOrder.BIG_ENDIAN)
                .long
            val endpointBytes = decoded.copyOfRange(FIXED_BYTES, decoded.size)
            val endpoint = decodeStrictUtf8(endpointBytes)
                ?: return ParseResult.Invalid("Remote address is damaged.")
            val endpointKind = classifyAndValidateRemoteUrl(endpoint)
                ?: return ParseResult.Invalid("Remote address is not acceptable.")
            val fingerprint = sha256ShortHex(hostKey)
            ParseResult.Valid(
                ParsedPairing(
                    canonicalCode = "$CODE_PREFIX$body",
                    endpoint = endpoint,
                    endpointKind = endpointKind,
                    hostKeyFingerprint = fingerprint,
                    expiresAtEpochSeconds = expiresAt,
                ),
            )
        } finally {
            decoded.fill(0)
        }
    }

    /**
     * Validates a remote endpoint string matching Rust `validate_remote_url`:
     * - `wss://host[:port][/path]`
     * - `ws://(127.0.0.1|localhost|[::1])[:port][/path]`
     * - `tcp://(127.0.0.1|localhost|[::1]):<port>` (no path, query, fragment, or credentials)
     */
    fun classifyAndValidateRemoteUrl(url: String): EndpointKind? {
        if (url.isEmpty() || url.length > MAX_REMOTE_URL_CHARS) return null
        if (url.any { it.isWhitespace() || it.isISOControl() || it == '\\' }) return null

        if (url.startsWith("tcp://")) {
            val rest = url.removePrefix("tcp://")
            if (rest.any { it == '/' || it == '?' || it == '#' || it == '@' }) return null
            val port = when {
                rest.startsWith("[::1]:") -> rest.removePrefix("[::1]:")
                rest.startsWith("127.0.0.1:") -> rest.removePrefix("127.0.0.1:")
                rest.startsWith("localhost:") -> rest.removePrefix("localhost:")
                else -> return null
            }
            return if (isValidPort(port)) EndpointKind.LOOPBACK_TCP else null
        }

        val secure = when {
            url.startsWith("wss://") -> true
            url.startsWith("ws://") -> false
            else -> return null
        }
        val rest = if (secure) url.removePrefix("wss://") else url.removePrefix("ws://")
        if (rest.any { it == '?' || it == '#' || it == '@' }) return null
        val authority = rest.substringBefore('/')
        val (host, bracketedIpv6) = parseAuthority(authority) ?: return null
        if (host.isEmpty()) return null
        if (!bracketedIpv6 && !isValidDnsOrIpv4Host(host)) return null

        return if (secure) {
            EndpointKind.SECURE_RELAY
        } else {
            val loopback = if (bracketedIpv6) {
                host == "::1"
            } else {
                host == "localhost" || host == "127.0.0.1"
            }
            if (loopback) EndpointKind.LOOPBACK_WS else null
        }
    }

    private fun parseAuthority(authority: String): Pair<String, Boolean>? {
        if (authority.startsWith("[")) {
            val close = authority.indexOf(']')
            if (close < 0) return null
            val inner = authority.substring(1, close)
            val tail = authority.substring(close + 1)
            if (tail.isNotEmpty()) {
                if (!tail.startsWith(":") || !isValidPort(tail.substring(1))) return null
            }
            if (!isSimpleIpv6Literal(inner)) return null
            return inner to true
        }
        if (authority.contains('[') || authority.contains(']')) return null
        val colon = authority.lastIndexOf(':')
        val host = if (colon >= 0) {
            val port = authority.substring(colon + 1)
            if (!isValidPort(port)) return null
            authority.substring(0, colon)
        } else {
            authority
        }
        if (host.contains(':')) return null
        return host to false
    }

    private fun isSimpleIpv6Literal(inner: String): Boolean {
        if (inner.isEmpty() || inner.length > 45) return false
        if (!inner.contains(':')) return false
        return inner.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' || it == ':' || it == '.' }
    }

    private fun isValidPort(port: String): Boolean {
        if (port.isEmpty() || !port.all { it in '0'..'9' }) return false
        val value = port.toIntOrNull() ?: return false
        return value in 1..65535
    }

    private fun isValidDnsOrIpv4Host(host: String): Boolean {
        if (host.startsWith('.') || host.endsWith('.') || host.contains("..")) return false
        return host.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it == '-' || it == '.' }
    }

    private fun decodeStrictUtf8(bytes: ByteArray): String? = try {
        Charsets.UTF_8.newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
            .decode(ByteBuffer.wrap(bytes))
            .toString()
    } catch (_: Exception) {
        null
    }

    private fun sha256ShortHex(bytes: ByteArray): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        val out = StringBuilder(16)
        for (i in 0 until 8) {
            val v = digest[i].toInt() and 0xFF
            out.append(HEX[v ushr 4])
            out.append(HEX[v and 0x0F])
        }
        return out.toString()
    }

    private const val HEX = "0123456789abcdef"
}
