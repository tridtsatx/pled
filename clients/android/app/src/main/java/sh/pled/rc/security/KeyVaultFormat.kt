package sh.pled.rc.security

/**
 * Pure JVM helper for the versioned AES-256-GCM envelope used by [KeyVaultImpl]:
 *
 * ```
 * [1 byte version = 0x01][12 bytes GCM IV][ciphertext + 16 bytes GCM tag]
 * ```
 */
object KeyVaultFormat {
    const val VERSION_V1: Byte = 0x01
    const val HEADER_BYTES: Int = 1
    const val IV_BYTES: Int = 12
    const val TAG_BYTES: Int = 16
    const val TAG_BITS: Int = TAG_BYTES * 8
    const val MIN_ENVELOPE_BYTES: Int = HEADER_BYTES + IV_BYTES + TAG_BYTES

    val AAD_V1: ByteArray = "pled.rc.identity.v1".encodeToByteArray()

    data class Envelope(
        val version: Byte,
        val iv: ByteArray,
        val ciphertextAndTag: ByteArray,
    ) {
        override fun equals(other: Any?): Boolean {
            if (this === other) return true
            if (other !is Envelope) return false
            return version == other.version &&
                iv.contentEquals(other.iv) &&
                ciphertextAndTag.contentEquals(other.ciphertextAndTag)
        }

        override fun hashCode(): Int {
            var result = version.toInt()
            result = 31 * result + iv.contentHashCode()
            result = 31 * result + ciphertextAndTag.contentHashCode()
            return result
        }
    }

    fun pack(iv: ByteArray, ciphertextAndTag: ByteArray): ByteArray {
        require(iv.size == IV_BYTES) { "GCM IV must be $IV_BYTES bytes, got ${iv.size}" }
        require(ciphertextAndTag.size >= TAG_BYTES) {
            "Ciphertext+tag must be at least $TAG_BYTES bytes, got ${ciphertextAndTag.size}"
        }
        val out = ByteArray(HEADER_BYTES + IV_BYTES + ciphertextAndTag.size)
        out[0] = VERSION_V1
        iv.copyInto(out, destinationOffset = HEADER_BYTES)
        ciphertextAndTag.copyInto(out, destinationOffset = HEADER_BYTES + IV_BYTES)
        return out
    }

    fun unpack(envelope: ByteArray): Envelope {
        require(envelope.size >= MIN_ENVELOPE_BYTES) {
            "Encrypted vault blob too short (${envelope.size} bytes; minimum $MIN_ENVELOPE_BYTES)"
        }
        val version = envelope[0]
        require(version == VERSION_V1) {
            "Unsupported vault envelope version: 0x${(version.toInt() and 0xFF).toString(16)}"
        }
        val iv = envelope.copyOfRange(HEADER_BYTES, HEADER_BYTES + IV_BYTES)
        val ciphertextAndTag = envelope.copyOfRange(HEADER_BYTES + IV_BYTES, envelope.size)
        return Envelope(
            version = version,
            iv = iv,
            ciphertextAndTag = ciphertextAndTag,
        )
    }

    fun zeroize(bytes: ByteArray?) {
        bytes?.fill(0)
    }
}
