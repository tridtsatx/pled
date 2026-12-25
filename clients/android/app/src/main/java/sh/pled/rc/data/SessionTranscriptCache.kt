package sh.pled.rc.data

import android.content.Context
import android.util.LruCache
import sh.pled.rc.data.SessionTranscriptCacheCodec.CachedSessionTranscript
import java.io.File
import java.security.MessageDigest

/**
 * Two-tier non-secret cache for recent session transcript chunks:
 * - In-memory [LruCache] (12 sessions) for instant 0ms switching between recent sessions.
 * - Disk cache under `cacheDir/pled-rc-sessions/` (up to 24 sessions, atomic temp+rename writes).
 */
class SessionTranscriptCache(context: Context) {
    private val cacheDir = File(context.applicationContext.cacheDir, CACHE_DIR_NAME)
    private val memory = LruCache<String, CachedSessionTranscript>(MAX_MEMORY_SESSIONS)
    private val diskLock = Any()

    fun peekMemory(hostName: String, sessionId: String): CachedSessionTranscript? {
        val key = memoryKey(hostName, sessionId)
        return synchronized(memory) { memory.get(key) }
    }

    fun load(hostName: String, sessionId: String): CachedSessionTranscript? {
        peekMemory(hostName, sessionId)?.let { return it }
        val file = sessionFile(hostName, sessionId)
        val raw = synchronized(diskLock) {
            if (!file.isFile) return null
            runCatching { file.readText(Charsets.UTF_8) }.getOrNull()
        } ?: return null
        val decoded = SessionTranscriptCacheCodec.decode(raw) ?: run {
            synchronized(diskLock) { file.delete() }
            return null
        }
        if (decoded.hostName != hostName || decoded.sessionId != sessionId) return null
        synchronized(memory) { memory.put(memoryKey(hostName, sessionId), decoded) }
        return decoded
    }

    fun save(entry: CachedSessionTranscript) {
        val key = memoryKey(entry.hostName, entry.sessionId)
        synchronized(memory) { memory.put(key, entry) }
        val encoded = SessionTranscriptCacheCodec.encode(entry)
        val file = sessionFile(entry.hostName, entry.sessionId)
        val temp = File(file.parentFile, "${file.name}.tmp")
        synchronized(diskLock) {
            runCatching {
                cacheDir.mkdirs()
                temp.writeText(encoded, Charsets.UTF_8)
                if (!temp.renameTo(file)) {
                    file.writeText(encoded, Charsets.UTF_8)
                    temp.delete()
                }
                pruneLocked()
            }
        }
    }

    fun removeSession(hostName: String, sessionId: String) {
        val key = memoryKey(hostName, sessionId)
        synchronized(memory) { memory.remove(key) }
        val file = sessionFile(hostName, sessionId)
        synchronized(diskLock) { file.delete() }
    }

    fun clearHost(hostName: String) {
        val prefix = "$hostName\u0000"
        synchronized(memory) {
            val snapshot = memory.snapshot()
            for (k in snapshot.keys) {
                if (k.startsWith(prefix)) memory.remove(k)
            }
        }
        val hostPrefix = "${sha256Hex(hostName).take(16)}_"
        synchronized(diskLock) {
            cacheDir.listFiles()?.forEach { file ->
                if (file.name.startsWith(hostPrefix)) {
                    file.delete()
                }
            }
        }
    }

    private fun pruneLocked() {
        val files = cacheDir.listFiles { f -> f.isFile && f.name.endsWith(EXT) } ?: return
        if (files.size <= MAX_DISK_SESSIONS) return
        files.sortBy { it.lastModified() }
        val excess = files.size - MAX_DISK_SESSIONS
        for (i in 0 until excess) {
            files[i].delete()
        }
    }

    private fun memoryKey(hostName: String, sessionId: String): String =
        "$hostName\u0000$sessionId"

    private fun sessionFile(hostName: String, sessionId: String): File {
        val hostHash = sha256Hex(hostName).take(16)
        val sessionHash = sha256Hex(sessionId).take(32)
        return File(cacheDir, "${hostHash}_${sessionHash}$EXT")
    }

    private fun sha256Hex(input: String): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(input.toByteArray(Charsets.UTF_8))
        val hex = CharArray(digest.size * 2)
        val digits = "0123456789abcdef"
        for (i in digest.indices) {
            val v = digest[i].toInt() and 0xFF
            hex[i * 2] = digits[v ushr 4]
            hex[i * 2 + 1] = digits[v and 0x0F]
        }
        return String(hex)
    }

    companion object {
        private const val CACHE_DIR_NAME = "pled-rc-sessions"
        private const val EXT = ".cache"
        private const val MAX_MEMORY_SESSIONS = 12
        const val MAX_DISK_SESSIONS = 24
    }
}
