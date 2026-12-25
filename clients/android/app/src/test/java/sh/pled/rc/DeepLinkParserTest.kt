package sh.pled.rc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.pled.rc.data.DeepLinkParser
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Base64

class DeepLinkParserTest {

    private fun buildCode(
        endpoint: String,
        expiresAt: Long = 1_900_000_000L,
        prefix: String = "pled://pair/1/",
        suffix: String = "",
    ): String {
        val raw = ByteArray(32 + 32 + 8 + endpoint.toByteArray().size)
        for (i in 0 until 32) raw[i] = (i + 1).toByte()
        for (i in 32 until 64) raw[i] = (0xAA).toByte()
        ByteBuffer.wrap(raw, 64, 8).order(ByteOrder.BIG_ENDIAN).putLong(expiresAt)
        endpoint.toByteArray().copyInto(raw, destinationOffset = 72)
        val encoded = Base64.getUrlEncoder().withoutPadding().encodeToString(raw)
        return "$prefix$encoded$suffix"
    }

    @Test
    fun parsesValidSecureRelayCodeAndNormalizesCaseAndQuery() {
        val code = buildCode(
            endpoint = "wss://relay.pled.sh:443/ws",
            expiresAt = 2_000_000_000L,
            prefix = "PLED://PAIR/1/",
            suffix = "/?utm=ignored#frag",
        )
        val result = DeepLinkParser.parse(code) as DeepLinkParser.ParseResult.Valid
        assertTrue(result.pairing.canonicalCode.startsWith("pled://pair/1/"))
        assertFalse(result.pairing.canonicalCode.contains("?"))
        assertEquals("wss://relay.pled.sh:443/ws", result.pairing.endpoint)
        assertEquals(DeepLinkParser.EndpointKind.SECURE_RELAY, result.pairing.endpointKind)
        assertEquals(16, result.pairing.hostKeyFingerprint.length)
        assertFalse(result.pairing.isExpired(1_999_999_999L))
        assertTrue(result.pairing.isExpired(2_000_000_000L))
    }

    @Test
    fun parsesLoopbackTcpAndWsEndpoints() {
        val tcp = DeepLinkParser.parse(buildCode("tcp://127.0.0.1:49152"))
        assertTrue(tcp is DeepLinkParser.ParseResult.Valid)
        assertEquals(
            DeepLinkParser.EndpointKind.LOOPBACK_TCP,
            (tcp as DeepLinkParser.ParseResult.Valid).pairing.endpointKind,
        )

        val ipv6Tcp = DeepLinkParser.parse(buildCode("tcp://[::1]:7777"))
        assertTrue(ipv6Tcp is DeepLinkParser.ParseResult.Valid)

        val localWs = DeepLinkParser.parse(buildCode("ws://localhost:8080/relay"))
        assertTrue(localWs is DeepLinkParser.ParseResult.Valid)
        assertEquals(
            DeepLinkParser.EndpointKind.LOOPBACK_WS,
            (localWs as DeepLinkParser.ParseResult.Valid).pairing.endpointKind,
        )
    }

    @Test
    fun rejectsUnsafeOrMalformedEndpointsAndNeverLeaksCode() {
        val secretBearing = buildCode("ws://example.com:8080/relay")
        val nonLoopbackWs = DeepLinkParser.parse(secretBearing) as DeepLinkParser.ParseResult.Invalid
        assertFalse(nonLoopbackWs.reason.contains(secretBearing.substringAfter("/1/")))

        assertNull(DeepLinkParser.classifyAndValidateRemoteUrl("http://example.com"))
        assertNull(DeepLinkParser.classifyAndValidateRemoteUrl("tcp://192.168.1.5:8080"))
        assertNull(DeepLinkParser.classifyAndValidateRemoteUrl("tcp://127.0.0.1:8080/path"))
        assertNull(DeepLinkParser.classifyAndValidateRemoteUrl("tcp://127.0.0.1:0"))
        assertNull(DeepLinkParser.classifyAndValidateRemoteUrl("wss://user:pass@relay.example.com"))
        assertNull(DeepLinkParser.classifyAndValidateRemoteUrl("wss://relay.example.com?q=1"))
        assertNotNull(DeepLinkParser.classifyAndValidateRemoteUrl("wss://relay.example.com"))
    }

    @Test
    fun rejectsInvalidPrefixesAndShortPayloads() {
        assertTrue(DeepLinkParser.parse("") is DeepLinkParser.ParseResult.Invalid)
        assertTrue(DeepLinkParser.parse("https://example.com") is DeepLinkParser.ParseResult.Invalid)
        assertTrue(DeepLinkParser.parse("pled://other/1/abc") is DeepLinkParser.ParseResult.Invalid)
        assertTrue(DeepLinkParser.parse("pled://pair/2/AAAA") is DeepLinkParser.ParseResult.Invalid)
        assertTrue(DeepLinkParser.parse("pled://pair/1/") is DeepLinkParser.ParseResult.Invalid)
        assertTrue(DeepLinkParser.parse("pled://pair/1/not-a-code") is DeepLinkParser.ParseResult.Invalid)
        assertTrue(DeepLinkParser.parse("pled://pair/1/AAAA") is DeepLinkParser.ParseResult.Invalid)
    }
}
