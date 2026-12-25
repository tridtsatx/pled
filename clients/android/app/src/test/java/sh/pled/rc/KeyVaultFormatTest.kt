package sh.pled.rc

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import sh.pled.rc.security.KeyVaultFormat

class KeyVaultFormatTest {

    @Test
    fun packsAndUnpacksVersionedEnvelope() {
        val iv = ByteArray(KeyVaultFormat.IV_BYTES) { (it + 1).toByte() }
        val ct = ByteArray(KeyVaultFormat.TAG_BYTES + 8) { (0x40 + it).toByte() }

        val packed = KeyVaultFormat.pack(iv, ct)
        assertEquals(KeyVaultFormat.VERSION_V1, packed[0])
        assertEquals(KeyVaultFormat.HEADER_BYTES + iv.size + ct.size, packed.size)

        val unpacked = KeyVaultFormat.unpack(packed)
        assertEquals(KeyVaultFormat.VERSION_V1, unpacked.version)
        assertArrayEquals(iv, unpacked.iv)
        assertArrayEquals(ct, unpacked.ciphertextAndTag)
    }

    @Test
    fun rejectsBadVersionTruncatedBlobAndBadIvLength() {
        val validIv = ByteArray(KeyVaultFormat.IV_BYTES)
        val validCt = ByteArray(KeyVaultFormat.TAG_BYTES)

        val badVersion = KeyVaultFormat.pack(validIv, validCt)
        badVersion[0] = 0x02
        assertThrows(IllegalArgumentException::class.java) { KeyVaultFormat.unpack(badVersion) }

        assertThrows(IllegalArgumentException::class.java) {
            KeyVaultFormat.unpack(ByteArray(KeyVaultFormat.MIN_ENVELOPE_BYTES - 1))
        }
        assertThrows(IllegalArgumentException::class.java) {
            KeyVaultFormat.pack(ByteArray(8), validCt)
        }
        assertThrows(IllegalArgumentException::class.java) {
            KeyVaultFormat.pack(validIv, ByteArray(KeyVaultFormat.TAG_BYTES - 1))
        }
    }

    @Test
    fun zeroizesByteArrayInPlace() {
        val secret = byteArrayOf(1, 2, 3, 4, 5)
        KeyVaultFormat.zeroize(secret)
        assertArrayEquals(ByteArray(5), secret)
    }
}
