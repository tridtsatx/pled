package sh.pled.rc.data

/**
 * Pure-Kotlin versioned encoder/decoder for caching non-secret startup metadata
 * (paired hosts and recent session rows) inside [StartupCache].
 *
 * Uses escaped `|`-delimited lines so JVM unit tests run without Android `org.json` stubs.
 */
object StartupCacheCodec {
    private const val HOSTS_HEADER_V1 = "v1-hosts"
    private const val HOSTS_HEADER_V2 = "v2-hosts"
    private const val SESSIONS_HEADER = "v1-sessions"
    const val MAX_CACHED_SESSIONS = 60

    fun encodeHosts(hosts: List<HostUiState>): String {
        val sb = StringBuilder()
        sb.append(HOSTS_HEADER_V2)
        for (host in hosts) {
            sb.append('\n')
            appendField(sb, host.name); sb.append('|')
            appendField(sb, host.relayUrl); sb.append('|')
            appendField(sb, host.roomId); sb.append('|')
            appendField(sb, host.deviceName); sb.append('|')
            appendNullable(sb, host.machineName)
        }
        return sb.toString()
    }

    fun decodeHosts(raw: String?): List<HostUiState> {
        if (raw.isNullOrEmpty()) return emptyList()
        val lines = raw.split('\n')
        val expectedFields = when (lines.firstOrNull()) {
            HOSTS_HEADER_V1 -> 4
            HOSTS_HEADER_V2 -> 5
            else -> return emptyList()
        }
        val result = ArrayList<HostUiState>(lines.size - 1)
        for (i in 1 until lines.size) {
            val line = lines[i]
            if (line.isEmpty()) continue
            val fields = splitEscaped(line)
            if (fields.size != expectedFields) return emptyList()
            val name = fields[0]
            if (name.isEmpty()) continue
            val machineName = if (expectedFields == 5) unescapeNullable(fields[4]) else null
            result += HostUiState(
                name = name,
                relayUrl = fields[1],
                roomId = fields[2],
                deviceName = fields[3],
                isActive = false,
                machineName = machineName,
            )
        }
        return result
    }

    fun encodeSessions(sessions: List<SessionUiState>): String {
        val capped = if (sessions.size > MAX_CACHED_SESSIONS) {
            sessions.subList(0, MAX_CACHED_SESSIONS)
        } else {
            sessions
        }
        val sb = StringBuilder()
        sb.append(SESSIONS_HEADER)
        for (session in capped) {
            sb.append('\n')
            appendField(sb, session.id); sb.append('|')
            appendNullable(sb, session.name); sb.append('|')
            appendField(sb, session.title); sb.append('|')
            appendField(sb, session.cwd); sb.append('|')
            appendNullable(sb, session.gitBranch); sb.append('|')
            sb.append(
                when (session.gitDirty) {
                    true -> "1"
                    false -> "0"
                    null -> ""
                },
            ); sb.append('|')
            sb.append(session.createdAtMs); sb.append('|')
            sb.append(session.updatedAtMs); sb.append('|')
            appendField(sb, session.provider); sb.append('|')
            appendField(sb, session.model); sb.append('|')
            appendField(sb, session.effort); sb.append('|')
            appendField(sb, session.mode); sb.append('|')
            sb.append(if (session.pinned) '1' else '0'); sb.append('|')
            appendNullable(sb, session.parentSession); sb.append('|')
            sb.append(session.branchedFromSeq?.toString().orEmpty())
        }
        return sb.toString()
    }

    fun decodeSessions(raw: String?): List<SessionUiState> {
        if (raw.isNullOrEmpty()) return emptyList()
        val lines = raw.split('\n')
        if (lines.firstOrNull() != SESSIONS_HEADER) return emptyList()
        val result = ArrayList<SessionUiState>((lines.size - 1).coerceAtMost(MAX_CACHED_SESSIONS))
        for (i in 1 until lines.size) {
            if (result.size >= MAX_CACHED_SESSIONS) break
            val line = lines[i]
            if (line.isEmpty()) continue
            val fields = splitEscaped(line)
            if (fields.size != 15) return emptyList()
            val id = fields[0]
            if (id.isEmpty()) continue
            val createdAtMs = fields[6].toLongOrNull() ?: return emptyList()
            val updatedAtMs = fields[7].toLongOrNull() ?: return emptyList()
            val gitDirty = when (fields[5]) {
                "1" -> true
                "0" -> false
                "" -> null
                else -> return emptyList()
            }
            val branchedFromSeq = if (fields[14].isEmpty()) {
                null
            } else {
                fields[14].toLongOrNull() ?: return emptyList()
            }
            result += SessionUiState(
                id = id,
                name = unescapeNullable(fields[1]),
                title = fields[2],
                cwd = fields[3],
                gitBranch = unescapeNullable(fields[4]),
                gitDirty = gitDirty,
                createdAtMs = createdAtMs,
                updatedAtMs = updatedAtMs,
                provider = fields[8],
                model = fields[9],
                effort = fields[10],
                mode = fields[11],
                firstPrompt = null,
                pinned = fields[12] == "1",
                parentSession = unescapeNullable(fields[13]),
                branchedFromSeq = branchedFromSeq,
                status = SessionStatusUi.IDLE,
            )
        }
        return result
    }

    private const val NULL_SENTINEL = "\\0"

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
        val out = ArrayList<String>(15)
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
