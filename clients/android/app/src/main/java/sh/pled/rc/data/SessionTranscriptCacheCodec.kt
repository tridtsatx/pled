package sh.pled.rc.data

/**
 * Pure-Kotlin versioned encoder/decoder for caching recent transcript chunks per session.
 *
 * Uses escaped `|`-delimited lines so JVM unit tests run without Android `org.json` stubs.
 * Drops unused [TranscriptItemUiState.rawJson] and caps item count and text length so disk
 * entries remain small and load in under a couple milliseconds.
 */
object SessionTranscriptCacheCodec {
    private const val HEADER_V1 = "v1-transcript"
    private const val META_TAG = "M"
    private const val ITEM_TAG = "I"
    private const val NULL_SENTINEL = "\\0"

    const val MAX_CACHED_ITEMS_PER_SESSION = 80
    const val MAX_CACHED_ITEM_TEXT_CHARS = 65_536

    data class CachedSessionTranscript(
        val sessionId: String,
        val hostName: String,
        val savedAtMs: Long,
        val hasMoreHistory: Boolean,
        val meta: SessionUiState?,
        val items: List<TranscriptItemUiState>,
    )

    fun encode(entry: CachedSessionTranscript): String {
        val sorted = if (entry.items.size <= 1) {
            entry.items
        } else {
            entry.items.sortedBy { it.seq }
        }
        val trimmedCount = (sorted.size - MAX_CACHED_ITEMS_PER_SESSION).coerceAtLeast(0)
        val tail = if (trimmedCount > 0) sorted.subList(trimmedCount, sorted.size) else sorted
        val effectiveHasMore = entry.hasMoreHistory || trimmedCount > 0

        val sb = StringBuilder(tail.size * 128 + 128)
        sb.append(HEADER_V1).append('|')
        appendField(sb, entry.hostName); sb.append('|')
        appendField(sb, entry.sessionId); sb.append('|')
        sb.append(entry.savedAtMs); sb.append('|')
        sb.append(if (effectiveHasMore) '1' else '0')

        entry.meta?.let { m ->
            sb.append('\n')
            sb.append(META_TAG).append('|')
            appendField(sb, m.id); sb.append('|')
            appendNullable(sb, m.name); sb.append('|')
            appendField(sb, m.title); sb.append('|')
            appendField(sb, m.cwd); sb.append('|')
            appendNullable(sb, m.gitBranch); sb.append('|')
            sb.append(
                when (m.gitDirty) {
                    true -> "1"
                    false -> "0"
                    null -> ""
                },
            ); sb.append('|')
            sb.append(m.createdAtMs); sb.append('|')
            sb.append(m.updatedAtMs); sb.append('|')
            appendField(sb, m.provider); sb.append('|')
            appendField(sb, m.model); sb.append('|')
            appendField(sb, m.effort); sb.append('|')
            appendField(sb, m.mode); sb.append('|')
            sb.append(if (m.pinned) '1' else '0'); sb.append('|')
            appendNullable(sb, m.parentSession); sb.append('|')
            sb.append(m.branchedFromSeq?.toString().orEmpty())
        }

        for (item in tail) {
            val cappedText = if (item.text.length > MAX_CACHED_ITEM_TEXT_CHARS) {
                item.text.substring(0, MAX_CACHED_ITEM_TEXT_CHARS)
            } else {
                item.text
            }
            val wasTruncated = item.truncated || item.text.length > MAX_CACHED_ITEM_TEXT_CHARS
            sb.append('\n')
            sb.append(ITEM_TAG).append('|')
            sb.append(item.seq); sb.append('|')
            appendField(sb, item.agent); sb.append('|')
            sb.append(item.tsMs); sb.append('|')
            appendField(sb, item.kind); sb.append('|')
            appendField(sb, cappedText); sb.append('|')
            sb.append(if (item.complete) '1' else '0'); sb.append('|')
            appendNullable(sb, item.callId); sb.append('|')
            appendNullable(sb, item.toolName); sb.append('|')
            appendNullable(sb, item.title); sb.append('|')
            appendNullable(sb, item.status); sb.append('|')
            sb.append(item.durationMs?.toString().orEmpty()); sb.append('|')
            sb.append(item.exitCode?.toString().orEmpty()); sb.append('|')
            sb.append(if (wasTruncated) '1' else '0')
        }
        return sb.toString()
    }

    fun decode(raw: String?): CachedSessionTranscript? {
        if (raw.isNullOrEmpty()) return null
        val lines = raw.split('\n')
        val header = splitEscaped(lines[0])
        if (header.size != 5 || header[0] != HEADER_V1) return null
        val hostName = header[1]
        val sessionId = header[2]
        if (hostName.isEmpty() || sessionId.isEmpty()) return null
        val savedAtMs = header[3].toLongOrNull() ?: return null
        val hasMoreHistory = header[4] == "1"

        var meta: SessionUiState? = null
        val items = ArrayList<TranscriptItemUiState>((lines.size - 1).coerceAtMost(MAX_CACHED_ITEMS_PER_SESSION))

        for (i in 1 until lines.size) {
            val line = lines[i]
            if (line.isEmpty()) continue
            val fields = splitEscaped(line)
            when (fields.firstOrNull()) {
                META_TAG -> {
                    if (fields.size != 16) return null
                    val createdAtMs = fields[7].toLongOrNull() ?: return null
                    val updatedAtMs = fields[8].toLongOrNull() ?: return null
                    val gitDirty = when (fields[6]) {
                        "1" -> true
                        "0" -> false
                        "" -> null
                        else -> return null
                    }
                    val branchedFromSeq = if (fields[15].isEmpty()) {
                        null
                    } else {
                        fields[15].toLongOrNull() ?: return null
                    }
                    meta = SessionUiState(
                        id = fields[1],
                        name = unescapeNullable(fields[2]),
                        title = fields[3],
                        cwd = fields[4],
                        gitBranch = unescapeNullable(fields[5]),
                        gitDirty = gitDirty,
                        createdAtMs = createdAtMs,
                        updatedAtMs = updatedAtMs,
                        provider = fields[9],
                        model = fields[10],
                        effort = fields[11],
                        mode = fields[12],
                        firstPrompt = null,
                        pinned = fields[13] == "1",
                        parentSession = unescapeNullable(fields[14]),
                        branchedFromSeq = branchedFromSeq,
                        status = SessionStatusUi.IDLE,
                    )
                }
                ITEM_TAG -> {
                    if (fields.size != 14) return null
                    if (items.size >= MAX_CACHED_ITEMS_PER_SESSION) continue
                    val seq = fields[1].toLongOrNull() ?: return null
                    val tsMs = fields[3].toLongOrNull() ?: return null
                    val durationMs = if (fields[11].isEmpty()) null else fields[11].toLongOrNull() ?: return null
                    val exitCode = if (fields[12].isEmpty()) null else fields[12].toIntOrNull() ?: return null
                    items += TranscriptItemUiState(
                        seq = seq,
                        agent = fields[2],
                        tsMs = tsMs,
                        kind = fields[4],
                        text = fields[5],
                        complete = fields[6] == "1",
                        callId = unescapeNullable(fields[7]),
                        toolName = unescapeNullable(fields[8]),
                        title = unescapeNullable(fields[9]),
                        status = unescapeNullable(fields[10]),
                        durationMs = durationMs,
                        exitCode = exitCode,
                        truncated = fields[13] == "1",
                        rawJson = "",
                    )
                }
                else -> return null
            }
        }
        return CachedSessionTranscript(
            sessionId = sessionId,
            hostName = hostName,
            savedAtMs = savedAtMs,
            hasMoreHistory = hasMoreHistory,
            meta = meta,
            items = items,
        )
    }

    private fun appendNullable(sb: StringBuilder, value: String?) {
        if (value == null) {
            sb.append(NULL_SENTINEL)
        } else {
            appendField(sb, value)
        }
    }

    private fun unescapeNullable(token: String): String? =
        if (token == NULL_SENTINEL) null else token

    private fun appendField(sb: StringBuilder, value: String) {
        for (i in value.indices) {
            when (val ch = value[i]) {
                '\\' -> sb.append("\\\\")
                '\n' -> sb.append("\\n")
                '\r' -> sb.append("\\r")
                '\t' -> sb.append("\\t")
                '|' -> sb.append("\\|")
                else -> sb.append(ch)
            }
        }
    }

    private fun splitEscaped(line: String): List<String> {
        val out = ArrayList<String>(16)
        val cur = StringBuilder()
        var i = 0
        while (i < line.length) {
            val ch = line[i]
            if (ch == '\\' && i + 1 < line.length) {
                val next = line[i + 1]
                when (next) {
                    '0' -> {
                        if (cur.isEmpty() && (i + 2 == line.length || line[i + 2] == '|')) {
                            cur.append(NULL_SENTINEL)
                        } else {
                            cur.append('0')
                        }
                    }
                    '\\' -> cur.append('\\')
                    'n' -> cur.append('\n')
                    'r' -> cur.append('\r')
                    't' -> cur.append('\t')
                    '|' -> cur.append('|')
                    else -> {
                        cur.append('\\')
                        cur.append(next)
                    }
                }
                i += 2
            } else if (ch == '|') {
                out += cur.toString()
                cur.setLength(0)
                i++
            } else {
                cur.append(ch)
                i++
            }
        }
        out += cur.toString()
        return out
    }
}
