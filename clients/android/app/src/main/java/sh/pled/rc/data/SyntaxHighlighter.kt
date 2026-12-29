package sh.pled.rc.data

/**
 * Pure Kotlin line tokenizer mirroring `pled-harness-render::syntax` for Android RC.
 * Zero Compose/Android dependencies so JVM unit tests run directly.
 */
object SyntaxHighlighter {
    const val MAX_LINE_CHARS = 2000
    const val MAX_TOTAL_CHARS = 100_000

    enum class TokenKind {
        KEYWORD,
        FUNCTION,
        TYPE,
        PROPERTY,
        STRING,
        NUMBER,
        COMMENT,
        OPERATOR,
        PLAIN,
    }

    data class Token(val kind: TokenKind, val text: String)

    enum class Lang {
        JSON,
        TS,
        RUST,
        PYTHON,
        BASH,
        YAML,
        TOML,
        SQL,
        HTML,
        CSS,
        CLIKE,
        RUBY,
        HTTP,
        MARKDOWN,
        DIFF,
    }

    private val ALIASES: Map<String, Lang> = mapOf(
        "json" to Lang.JSON, "jsonc" to Lang.JSON, "json5" to Lang.JSON, "jsonl" to Lang.JSON,
        "ts" to Lang.TS, "tsx" to Lang.TS, "mts" to Lang.TS, "cts" to Lang.TS, "typescript" to Lang.TS,
        "js" to Lang.TS, "jsx" to Lang.TS, "mjs" to Lang.TS, "cjs" to Lang.TS, "javascript" to Lang.TS,
        "rs" to Lang.RUST, "rust" to Lang.RUST,
        "py" to Lang.PYTHON, "pyi" to Lang.PYTHON, "pyw" to Lang.PYTHON, "python" to Lang.PYTHON, "python3" to Lang.PYTHON,
        "sh" to Lang.BASH, "bash" to Lang.BASH, "zsh" to Lang.BASH, "ksh" to Lang.BASH, "shell" to Lang.BASH,
        "yaml" to Lang.YAML, "yml" to Lang.YAML,
        "toml" to Lang.TOML,
        "sql" to Lang.SQL, "psql" to Lang.SQL, "mysql" to Lang.SQL, "pgsql" to Lang.SQL,
        "html" to Lang.HTML, "htm" to Lang.HTML, "xhtml" to Lang.HTML, "xml" to Lang.HTML, "svg" to Lang.HTML, "vue" to Lang.HTML, "svelte" to Lang.HTML,
        "css" to Lang.CSS, "scss" to Lang.CSS, "less" to Lang.CSS,
        "go" to Lang.CLIKE, "golang" to Lang.CLIKE, "java" to Lang.CLIKE,
        "kt" to Lang.CLIKE, "kts" to Lang.CLIKE, "kotlin" to Lang.CLIKE,
        "swift" to Lang.CLIKE, "c" to Lang.CLIKE, "h" to Lang.CLIKE,
        "cpp" to Lang.CLIKE, "cc" to Lang.CLIKE, "cxx" to Lang.CLIKE, "hpp" to Lang.CLIKE, "c++" to Lang.CLIKE,
        "cs" to Lang.CLIKE, "csharp" to Lang.CLIKE, "php" to Lang.CLIKE, "scala" to Lang.CLIKE, "dart" to Lang.CLIKE,
        "rb" to Lang.RUBY, "ruby" to Lang.RUBY,
        "http" to Lang.HTTP, "rest" to Lang.HTTP,
        "md" to Lang.MARKDOWN, "mdx" to Lang.MARKDOWN, "markdown" to Lang.MARKDOWN,
        "diff" to Lang.DIFF, "patch" to Lang.DIFF,
    )

    private val FILE_NAMES: Map<String, Lang> = mapOf(
        ".bashrc" to Lang.BASH, ".zshrc" to Lang.BASH, ".profile" to Lang.BASH,
        "cargo.lock" to Lang.TOML, "pipfile" to Lang.TOML, "gemfile" to Lang.RUBY, "rakefile" to Lang.RUBY,
    )

    private val PLAIN_HINTS = setOf("", "text", "txt", "plain", "plaintext", "output")
    private val JSON_KEYWORDS = setOf("true", "false", "null")
    private val HTTP_METHODS = setOf("GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE", "CONNECT")

    private val TS_KEYWORDS = setOf(
        "abstract", "as", "async", "await", "break", "case", "catch", "class", "const", "continue",
        "declare", "default", "delete", "do", "else", "enum", "export", "extends", "false", "finally",
        "for", "from", "function", "get", "if", "implements", "import", "in", "instanceof", "interface",
        "is", "keyof", "let", "namespace", "new", "null", "of", "private", "protected", "public",
        "readonly", "return", "set", "static", "super", "switch", "this", "throw", "true", "try",
        "type", "typeof", "undefined", "var", "while", "with", "yield",
    )

    private val RUST_KEYWORDS = setOf(
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
        "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
        "ref", "return", "self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use",
        "where", "while",
    )

    private val PYTHON_KEYWORDS = setOf(
        "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def", "del",
        "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is",
        "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with",
        "yield", "False", "None", "True",
    )

    private val BASH_KEYWORDS = setOf(
        "case", "coproc", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if", "in",
        "select", "then", "time", "until", "while",
    )

    private val YAML_KEYWORDS = setOf("false", "no", "null", "off", "on", "true", "yes", "Null", "TRUE", "FALSE", "Yes", "No", "On", "Off")
    private val TOML_KEYWORDS = setOf("true", "false")

    private val SQL_KEYWORDS = setOf(
        "ADD", "ALL", "ALTER", "AND", "AS", "ASC", "BEGIN", "BETWEEN", "BY", "CASCADE", "CASE",
        "CHECK", "COLUMN", "COMMIT", "CONSTRAINT", "CREATE", "CROSS", "DATABASE", "DEFAULT", "DELETE",
        "DESC", "DISTINCT", "DROP", "ELSE", "END", "EXISTS", "FALSE", "FOREIGN", "FROM", "FULL",
        "GRANT", "GROUP", "HAVING", "IF", "IN", "INDEX", "INNER", "INSERT", "INTO", "IS", "JOIN",
        "KEY", "LEFT", "LIKE", "LIMIT", "NOT", "NULL", "OFFSET", "ON", "OR", "ORDER", "OUTER",
        "PRIMARY", "REFERENCES", "REPLACE", "RETURNING", "RIGHT", "SELECT", "SET", "TABLE", "THEN",
        "TRANSACTION", "TRIGGER", "TRUE", "UNION", "UNIQUE", "UPDATE", "USING", "VALUES", "VIEW",
        "WHEN", "WHERE", "WITH",
    )

    private val CLIKE_KEYWORDS = setOf(
        "abstract", "as", "async", "await", "bool", "boolean", "break", "case", "catch", "class",
        "const", "continue", "default", "defer", "do", "else", "enum", "extends", "false", "final",
        "finally", "for", "fun", "func", "function", "get", "go", "guard", "if", "implements", "import",
        "in", "init", "inline", "interface", "internal", "is", "let", "map", "namespace", "new", "nil",
        "null", "object", "override", "package", "private", "protected", "protocol", "public", "range",
        "return", "sealed", "select", "self", "set", "static", "struct", "super", "suspend", "switch",
        "this", "throw", "throws", "true", "try", "type", "typedef", "using", "val", "var", "void",
        "when", "where", "while", "yield",
    )

    private val RUBY_KEYWORDS = setOf(
        "alias", "and", "begin", "break", "case", "class", "def", "do", "else", "elsif", "end",
        "ensure", "false", "for", "if", "in", "module", "next", "nil", "not", "or", "private",
        "protected", "public", "raise", "require", "rescue", "return", "self", "super", "then",
        "true", "unless", "until", "when", "while", "yield",
    )

    fun looksLikeJson(content: String): Boolean {
        val trimmed = content.trim()
        if (trimmed.isEmpty()) return false
        val first = trimmed[0]
        if (first != '{' && first != '[') return false
        return '"' in trimmed && (':' in trimmed || first == '[')
    }

    fun detectLang(hint: String?, content: String = ""): Lang? {
        val token = (hint ?: "").trim().split(Regex("[\\s,{]")).firstOrNull()?.lowercase().orEmpty()
        if (token.isNotEmpty() && token !in PLAIN_HINTS) {
            val fileName = token.substringAfterLast('/').substringAfterLast('\\')
            FILE_NAMES[fileName]?.let { return it }
            val dot = fileName.lastIndexOf('.')
            if (dot != -1) {
                ALIASES[fileName.substring(dot + 1)]?.let { return it }
            }
            ALIASES[fileName]?.let { return it }
        }
        if (content.isNotEmpty() && token in PLAIN_HINTS && looksLikeJson(content)) {
            return Lang.JSON
        }
        return null
    }

    fun inferToolLang(name: String, title: String, body: String): String? {
        val lower = name.lowercase()
        if ("bash" in lower || "shell" in lower || "exec" in lower) {
            return if (looksLikeJson(body)) "json" else "bash"
        }
        if ("read" in lower || "view" in lower || "edit" in lower || "write" in lower || "patch" in lower) {
            val candidate = title.trim().split(Regex("\\s+")).firstOrNull { part ->
                val cleaned = part.trimEnd { it.isDigit() || it == ':' }
                '.' in cleaned && detectLang(cleaned) != null
            }
            if (candidate != null) return candidate.trimEnd { it.isDigit() || it == ':' }
        }
        return if (looksLikeJson(body)) "json" else null
    }

    private sealed interface BlockState {
        data class Until(val end: String, val kind: TokenKind, val escape: Boolean) : BlockState
        data class Fence(val char: Char, val len: Int, val inner: Lang?) : BlockState
    }

    private class State(var block: BlockState? = null, var innerState: State? = null)

    private class Sink {
        val tokens = ArrayList<Token>()
        fun add(kind: TokenKind, text: String) {
            if (text.isEmpty()) return
            if (tokens.isNotEmpty() && tokens.last().kind == kind) {
                val last = tokens.removeAt(tokens.lastIndex)
                tokens.add(Token(kind, last.text + text))
            } else {
                tokens.add(Token(kind, text))
            }
        }
    }

    fun tokenize(code: String, langHint: String?): List<List<Token>> {
        val lines = code.split('\n')
        if (code.length > MAX_TOTAL_CHARS) {
            return lines.map { listOf(Token(TokenKind.PLAIN, it)) }
        }
        val lang = detectLang(langHint, code) ?: return lines.map { listOf(Token(TokenKind.PLAIN, it)) }
        val state = State()
        return lines.map { lexLine(it, lang, state) }
    }

    private fun lexLine(line: String, lang: Lang, state: State): List<Token> {
        if (line.length > MAX_LINE_CHARS) {
            return listOf(Token(TokenKind.PLAIN, line))
        }
        val out = Sink()
        var pos = 0
        when (val blk = state.block) {
            is BlockState.Fence -> {
                val trimmed = line.trimStart(' ', '\t')
                val wsLen = line.length - trimmed.length
                val run = trimmed.takeWhile { it == blk.char }.length
                if (run >= blk.len && trimmed.substring(run).isBlank()) {
                    if (wsLen > 0) out.add(TokenKind.PLAIN, line.substring(0, wsLen))
                    out.add(TokenKind.OPERATOR, trimmed.substring(0, run))
                    if (run < trimmed.length) out.add(TokenKind.PLAIN, trimmed.substring(run))
                    state.block = null
                    state.innerState = null
                    return out.tokens
                }
                if (blk.inner != null) {
                    val inner = state.innerState ?: State().also { state.innerState = it }
                    return lexLine(line, blk.inner, inner)
                }
                return listOf(Token(TokenKind.PLAIN, line))
            }
            is BlockState.Until -> {
                var i = 0
                var closed = false
                while (i < line.length) {
                    if (blk.escape && line[i] == '\\') {
                        i += 2
                        continue
                    }
                    if (line.startsWith(blk.end, i)) {
                        i += blk.end.length
                        closed = true
                        break
                    }
                    i += 1
                }
                out.add(blk.kind, line.substring(0, i.coerceAtMost(line.length)))
                if (!closed) return out.tokens
                state.block = null
                pos = i
            }
            null -> {}
        }

        when (lang) {
            Lang.JSON -> lexJson(line, pos, out, state)
            Lang.HTTP -> lexHttp(line, pos, out, state)
            Lang.MARKDOWN -> lexMarkdown(line, out, state)
            Lang.DIFF -> lexDiff(line, out)
            Lang.YAML -> lexYaml(line, pos, out)
            Lang.TOML -> lexToml(line, pos, out)
            Lang.BASH -> lexBash(line, pos, out, state)
            Lang.PYTHON -> lexWords(line, pos, out, state, PYTHON_KEYWORDS, "#", false, false)
            Lang.SQL -> lexWords(line, pos, out, state, SQL_KEYWORDS, "--", false, true)
            Lang.RUBY -> lexWords(line, pos, out, state, RUBY_KEYWORDS, "#", false, false)
            Lang.HTML -> lexHtml(line, pos, out, state)
            Lang.CSS -> lexCss(line, pos, out, state)
            Lang.RUST -> lexWords(line, pos, out, state, RUST_KEYWORDS, "//", false, false)
            Lang.TS -> lexWords(line, pos, out, state, TS_KEYWORDS, "//", false, false)
            Lang.CLIKE -> lexWords(line, pos, out, state, CLIKE_KEYWORDS, "//", false, false)
        }
        return out.tokens
    }

    private fun readQuoted(line: String, start: Int, quote: Char, escape: Boolean): Pair<Int, Boolean> {
        var i = start + 1
        while (i < line.length) {
            if (escape && line[i] == '\\') {
                i += 2
                continue
            }
            if (line[i] == quote) return (i + 1) to true
            i += 1
        }
        return line.length to false
    }

    private fun lexJson(line: String, start: Int, out: Sink, state: State) {
        var i = start
        while (i < line.length) {
            val ch = line[i]
            when {
                ch.isWhitespace() -> {
                    var j = i + 1
                    while (j < line.length && line[j].isWhitespace()) j += 1
                    out.add(TokenKind.PLAIN, line.substring(i, j)); i = j
                }
                line.startsWith("//", i) -> {
                    out.add(TokenKind.COMMENT, line.substring(i)); return
                }
                line.startsWith("/*", i) -> {
                    val close = line.indexOf("*/", i + 2)
                    if (close == -1) {
                        out.add(TokenKind.COMMENT, line.substring(i))
                        state.block = BlockState.Until("*/", TokenKind.COMMENT, false)
                        return
                    }
                    out.add(TokenKind.COMMENT, line.substring(i, close + 2)); i = close + 2
                }
                ch == '"' || ch == '\'' -> {
                    val (end, _) = readQuoted(line, i, ch, true)
                    val isKey = line.substring(end).trimStart().startsWith(':')
                    out.add(if (isKey) TokenKind.PROPERTY else TokenKind.STRING, line.substring(i, end))
                    i = end
                }
                ch.isDigit() || (ch == '-' && i + 1 < line.length && line[i + 1].isDigit()) -> {
                    var j = i + 1
                    while (j < line.length && (line[j].isLetterOrDigit() || line[j] in ".+-_")) j += 1
                    out.add(TokenKind.NUMBER, line.substring(i, j)); i = j
                }
                ch.isLetter() || ch == '_' -> {
                    var j = i + 1
                    while (j < line.length && (line[j].isLetterOrDigit() || line[j] == '_')) j += 1
                    val word = line.substring(i, j)
                    val kind = when {
                        word in JSON_KEYWORDS -> TokenKind.KEYWORD
                        line.substring(j).trimStart().startsWith(':') -> TokenKind.PROPERTY
                        else -> TokenKind.PLAIN
                    }
                    out.add(kind, word); i = j
                }
                ch in "{}[]:," -> {
                    out.add(TokenKind.OPERATOR, ch.toString()); i += 1
                }
                else -> {
                    out.add(TokenKind.PLAIN, ch.toString()); i += 1
                }
            }
        }
    }

    private fun lexHttp(line: String, start: Int, out: Sink, state: State) {
        var i = start
        while (i < line.length && line[i].isWhitespace()) i += 1
        if (i > start) out.add(TokenKind.PLAIN, line.substring(start, i))
        if (i >= line.length) return
        val rest = line.substring(i)
        if (rest.startsWith("###") || rest.startsWith("#") || rest.startsWith("//")) {
            out.add(TokenKind.COMMENT, rest); return
        }
        if (rest.startsWith("HTTP/")) {
            val sp = rest.indexOf(' ')
            if (sp == -1) {
                out.add(TokenKind.KEYWORD, rest); return
            }
            out.add(TokenKind.KEYWORD, rest.substring(0, sp))
            val after = rest.substring(sp).trimStart()
            out.add(TokenKind.PLAIN, rest.substring(sp, rest.length - after.length))
            val codeLen = after.takeWhile { it.isDigit() }.length
            if (codeLen == 3) {
                out.add(TokenKind.NUMBER, after.substring(0, 3))
                if (after.length > 3) out.add(TokenKind.TYPE, after.substring(3))
            } else {
                out.add(TokenKind.PLAIN, after)
            }
            return
        }
        val firstSpace = rest.indexOf(' ')
        if (firstSpace > 0 && rest.substring(0, firstSpace) in HTTP_METHODS) {
            out.add(TokenKind.KEYWORD, rest.substring(0, firstSpace))
            var p = firstSpace
            while (p < rest.length && rest[p].isWhitespace()) {
                out.add(TokenKind.PLAIN, rest[p].toString()); p += 1
            }
            val targetEnd = rest.indexOf(' ', p).let { if (it == -1) rest.length else it }
            val target = rest.substring(p, targetEnd)
            var t = 0
            while (t < target.length) {
                val open = target.indexOf('{', t)
                if (open == -1) {
                    out.add(TokenKind.PLAIN, target.substring(t)); break
                }
                if (open > t) out.add(TokenKind.PLAIN, target.substring(t, open))
                val close = target.indexOf('}', open + 1)
                if (close == -1) {
                    out.add(TokenKind.PLAIN, target.substring(open)); break
                }
                out.add(TokenKind.TYPE, target.substring(open, close + 1))
                t = close + 1
            }
            if (targetEnd < rest.length) {
                val tail = rest.substring(targetEnd)
                val trimmedTail = tail.trimStart()
                out.add(TokenKind.PLAIN, tail.substring(0, tail.length - trimmedTail.length))
                if (trimmedTail.startsWith("HTTP/")) {
                    out.add(TokenKind.KEYWORD, "HTTP/")
                    out.add(TokenKind.NUMBER, trimmedTail.substring(5))
                } else {
                    out.add(TokenKind.PLAIN, trimmedTail)
                }
            }
            return
        }
        val colon = rest.indexOf(':')
        if (colon > 0 && rest.substring(0, colon).all { it.isLetterOrDigit() || it == '-' }) {
            out.add(TokenKind.FUNCTION, rest.substring(0, colon))
            out.add(TokenKind.OPERATOR, ":")
            out.add(TokenKind.PLAIN, rest.substring(colon + 1))
            return
        }
        lexJson(line, i, out, state)
    }

    private fun lexMarkdown(line: String, out: Sink, state: State) {
        val trimmed = line.trimStart(' ', '\t')
        val wsLen = line.length - trimmed.length
        if (trimmed.isNotEmpty() && (trimmed[0] == '`' || trimmed[0] == '~')) {
            val ch = trimmed[0]
            val run = trimmed.takeWhile { it == ch }.length
            val after = trimmed.substring(run)
            if (run >= 3 && (ch == '~' || '`' !in after)) {
                if (wsLen > 0) out.add(TokenKind.PLAIN, line.substring(0, wsLen))
                out.add(TokenKind.OPERATOR, trimmed.substring(0, run))
                val info = after.trim()
                if (after.isNotEmpty()) out.add(TokenKind.TYPE, after)
                state.block = BlockState.Fence(ch, run, if (info.isEmpty()) null else detectLang(info))
                state.innerState = State()
                return
            }
        }
        if (trimmed.startsWith('#')) {
            val hashes = trimmed.takeWhile { it == '#' }.length
            if (hashes in 1..6 && trimmed.getOrNull(hashes) == ' ') {
                if (wsLen > 0) out.add(TokenKind.PLAIN, line.substring(0, wsLen))
                out.add(TokenKind.KEYWORD, trimmed.substring(0, hashes))
                out.add(TokenKind.TYPE, trimmed.substring(hashes))
                return
            }
        }
        var i = 0
        while (i < line.length) {
            val ch = line[i]
            when {
                ch == '`' -> {
                    var j = i
                    while (j < line.length && line[j] == '`') j += 1
                    val n = j - i
                    val close = findExactTicks(line, j, n)
                    if (close != -1) {
                        out.add(TokenKind.STRING, line.substring(i, close + n))
                        i = close + n
                    } else {
                        out.add(TokenKind.PLAIN, line.substring(i, j))
                        i = j
                    }
                }
                (ch == '*' || ch == '_') && line.getOrNull(i + 1) == ch -> {
                    val prevOk = ch != '_' || i == 0 || !line[i - 1].isLetterOrDigit()
                    val after = i + 2
                    val close = if (prevOk && after < line.length && !line[after].isWhitespace()) {
                        line.indexOf("$ch$ch", after + 1)
                    } else -1
                    val nextOk = ch != '_' || close == -1 || close + 2 >= line.length || !line[close + 2].isLetterOrDigit()
                    if (close != -1 && !line[close - 1].isWhitespace() && nextOk) {
                        out.add(TokenKind.TYPE, line.substring(i, close + 2))
                        i = close + 2
                    } else {
                        out.add(TokenKind.PLAIN, "$ch$ch"); i += 2
                    }
                }
                ch == '*' || ch == '_' -> {
                    val prevOk = ch != '_' || i == 0 || !line[i - 1].isLetterOrDigit()
                    var close = -1
                    if (prevOk && i + 1 < line.length && !line[i + 1].isWhitespace()) {
                        var k = i + 2
                        while (k < line.length) {
                            if (line[k] == ch && line[k - 1] != ch && line.getOrNull(k + 1) != ch && !line[k - 1].isWhitespace()) {
                                val nextOk = ch != '_' || k + 1 >= line.length || !line[k + 1].isLetterOrDigit()
                                if (nextOk) { close = k; break }
                            }
                            k += 1
                        }
                    }
                    if (close != -1) {
                        out.add(TokenKind.TYPE, line.substring(i, close + 1))
                        i = close + 1
                    } else {
                        out.add(TokenKind.PLAIN, ch.toString()); i += 1
                    }
                }
                ch == '[' -> {
                    val close = line.indexOf(']', i + 1)
                    if (close != -1) {
                        out.add(TokenKind.FUNCTION, line.substring(i, close + 1))
                        i = close + 1
                        if (line.getOrNull(i) == '(') {
                            val pClose = line.indexOf(')', i + 1)
                            if (pClose != -1) {
                                out.add(TokenKind.STRING, line.substring(i, pClose + 1))
                                i = pClose + 1
                            }
                        }
                    } else {
                        out.add(TokenKind.PLAIN, ch.toString()); i += 1
                    }
                }
                else -> {
                    out.add(TokenKind.PLAIN, ch.toString()); i += 1
                }
            }
        }
    }

    private fun findExactTicks(line: String, start: Int, n: Int): Int {
        var i = start
        while (i < line.length) {
            if (line[i] == '`') {
                var j = i
                while (j < line.length && line[j] == '`') j += 1
                if (j - i == n) return i
                i = j
            } else {
                i += 1
            }
        }
        return -1
    }

    private fun lexDiff(line: String, out: Sink) {
        when {
            line.startsWith("+++ ") || line.startsWith("--- ") || line.startsWith("diff --git ") -> out.add(TokenKind.OPERATOR, line)
            line.startsWith("@@") -> out.add(TokenKind.TYPE, line)
            line.startsWith("+") -> out.add(TokenKind.STRING, line)
            line.startsWith("-") -> out.add(TokenKind.KEYWORD, line)
            else -> out.add(TokenKind.PLAIN, line)
        }
    }

    private fun lexYaml(line: String, start: Int, out: Sink) {
        var i = start
        while (i < line.length) {
            val ch = line[i]
            when {
                ch.isWhitespace() -> { out.add(TokenKind.PLAIN, ch.toString()); i += 1 }
                ch == '#' && (i == 0 || line[i - 1].isWhitespace() || line[i - 1] == ':') -> {
                    out.add(TokenKind.COMMENT, line.substring(i)); return
                }
                ch == '"' || ch == '\'' -> {
                    val (end, _) = readQuoted(line, i, ch, ch == '"')
                    out.add(TokenKind.STRING, line.substring(i, end)); i = end
                }
                ch.isDigit() -> {
                    var j = i + 1
                    while (j < line.length && (line[j].isLetterOrDigit() || line[j] in ".:-+_")) j += 1
                    out.add(TokenKind.NUMBER, line.substring(i, j)); i = j
                }
                ch.isLetter() || ch == '_' -> {
                    var j = i + 1
                    while (j < line.length && (line[j].isLetterOrDigit() || line[j] in "_-")) j += 1
                    val word = line.substring(i, j)
                    val isKey = line.substring(j).trimStart().startsWith(':')
                    out.add(
                        when {
                            isKey -> TokenKind.PROPERTY
                            word in YAML_KEYWORDS -> TokenKind.KEYWORD
                            else -> TokenKind.PLAIN
                        },
                        word,
                    )
                    i = j
                }
                ch in ":,{}[]-&*!|" -> { out.add(TokenKind.OPERATOR, ch.toString()); i += 1 }
                else -> { out.add(TokenKind.PLAIN, ch.toString()); i += 1 }
            }
        }
    }

    private fun lexToml(line: String, start: Int, out: Sink) {
        val trimmed = line.substring(start).trimStart()
        if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
            out.add(TokenKind.TYPE, line.substring(start)); return
        }
        lexWords(line, start, out, State(), TOML_KEYWORDS, "#", false, false, propertyBeforeEq = true)
    }

    private fun lexBash(line: String, start: Int, out: Sink, state: State) {
        var i = start
        var expectCmd = true
        while (i < line.length) {
            val ch = line[i]
            when {
                ch.isWhitespace() -> { out.add(TokenKind.PLAIN, ch.toString()); i += 1 }
                ch == '#' && (i == 0 || line[i - 1] in " \t;|&(") -> {
                    out.add(TokenKind.COMMENT, line.substring(i)); return
                }
                ch == '"' || ch == '\'' || ch == '`' -> {
                    val (end, closed) = readQuoted(line, i, ch, ch != '\'')
                    out.add(TokenKind.STRING, line.substring(i, end))
                    if (!closed) { state.block = BlockState.Until(ch.toString(), TokenKind.STRING, ch != '\''); return }
                    expectCmd = ch == '`'
                    i = end
                }
                ch == '$' -> {
                    var j = i + 1
                    if (line.getOrNull(j) == '{') {
                        val close = line.indexOf('}', j + 1)
                        j = if (close == -1) line.length else close + 1
                    } else {
                        while (j < line.length && (line[j].isLetterOrDigit() || line[j] == '_')) j += 1
                    }
                    out.add(TokenKind.TYPE, line.substring(i, j)); i = j; expectCmd = false
                }
                ch in "|;&(){}<>!" -> {
                    out.add(TokenKind.OPERATOR, ch.toString()); i += 1; expectCmd = true
                }
                ch == '-' && line.getOrNull(i + 1)?.let { it.isLetter() || it == '-' } == true -> {
                    var j = i + 1
                    while (j < line.length && !line[j].isWhitespace()) j += 1
                    out.add(TokenKind.KEYWORD, line.substring(i, j)); i = j; expectCmd = false
                }
                ch.isDigit() -> {
                    var j = i + 1
                    while (j < line.length && (line[j].isLetterOrDigit() || line[j] in "._")) j += 1
                    out.add(TokenKind.NUMBER, line.substring(i, j)); i = j; expectCmd = false
                }
                ch.isLetter() || ch == '_' -> {
                    var j = i + 1
                    while (j < line.length && (line[j].isLetterOrDigit() || line[j] in "_.-/")) j += 1
                    val word = line.substring(i, j)
                    when {
                        line.getOrNull(j) == '=' -> out.add(TokenKind.TYPE, word)
                        word in BASH_KEYWORDS -> {
                            out.add(TokenKind.KEYWORD, word)
                            expectCmd = word in setOf("if", "elif", "else", "then", "while", "until", "do", "function", "time")
                        }
                        expectCmd -> { out.add(TokenKind.FUNCTION, word); expectCmd = false }
                        else -> { out.add(TokenKind.PLAIN, word); expectCmd = false }
                    }
                    i = j
                }
                else -> { out.add(TokenKind.PLAIN, ch.toString()); i += 1 }
            }
        }
    }

    private fun lexHtml(line: String, start: Int, out: Sink, state: State) {
        var i = start
        while (i < line.length) {
            if (line.startsWith("<!--", i)) {
                val close = line.indexOf("-->", i + 4)
                if (close == -1) {
                    out.add(TokenKind.COMMENT, line.substring(i))
                    state.block = BlockState.Until("-->", TokenKind.COMMENT, false); return
                }
                out.add(TokenKind.COMMENT, line.substring(i, close + 3)); i = close + 3; continue
            }
            val lt = line.indexOf('<', i)
            if (lt == -1) { out.add(TokenKind.PLAIN, line.substring(i)); return }
            if (lt > i) out.add(TokenKind.PLAIN, line.substring(i, lt))
            val isClose = line.getOrNull(lt + 1) == '/'
            val nameStart = lt + if (isClose) 2 else 1
            if (nameStart >= line.length || !(line[nameStart].isLetter() || line[nameStart] == '!')) {
                out.add(TokenKind.PLAIN, "<"); i = lt + 1; continue
            }
            out.add(TokenKind.OPERATOR, if (isClose) "</" else "<")
            var j = nameStart + 1
            while (j < line.length && (line[j].isLetterOrDigit() || line[j] in "-:.")) j += 1
            out.add(TokenKind.KEYWORD, line.substring(nameStart, j))
            i = j
            while (i < line.length) {
                val ch = line[i]
                when {
                    ch.isWhitespace() -> { out.add(TokenKind.PLAIN, ch.toString()); i += 1 }
                    line.startsWith("/>", i) -> { out.add(TokenKind.OPERATOR, "/>"); i += 2; break }
                    ch == '>' -> { out.add(TokenKind.OPERATOR, ">"); i += 1; break }
                    ch == '=' -> { out.add(TokenKind.OPERATOR, "="); i += 1 }
                    ch == '"' || ch == '\'' -> {
                        val (end, _) = readQuoted(line, i, ch, false)
                        out.add(TokenKind.STRING, line.substring(i, end)); i = end
                    }
                    else -> {
                        var k = i + 1
                        while (k < line.length && line[k] !in " \t=/>\"'") k += 1
                        out.add(TokenKind.TYPE, line.substring(i, k)); i = k
                    }
                }
            }
        }
    }

    private fun lexCss(line: String, start: Int, out: Sink, state: State) {
        var i = start
        var stmtStart = true
        var inValue = false
        while (i < line.length) {
            val ch = line[i]
            when {
                ch.isWhitespace() -> { out.add(TokenKind.PLAIN, ch.toString()); i += 1 }
                line.startsWith("/*", i) -> {
                    val close = line.indexOf("*/", i + 2)
                    if (close == -1) {
                        out.add(TokenKind.COMMENT, line.substring(i))
                        state.block = BlockState.Until("*/", TokenKind.COMMENT, false); return
                    }
                    out.add(TokenKind.COMMENT, line.substring(i, close + 2)); i = close + 2
                }
                ch == '"' || ch == '\'' -> {
                    val (end, _) = readQuoted(line, i, ch, true)
                    out.add(TokenKind.STRING, line.substring(i, end)); i = end; stmtStart = false
                }
                ch in "{};" -> { out.add(TokenKind.OPERATOR, ch.toString()); i += 1; stmtStart = true; inValue = false }
                ch == ':' -> { out.add(TokenKind.OPERATOR, ":"); i += 1; inValue = true }
                ch == '#' -> {
                    var j = i + 1
                    while (j < line.length && (line[j].isLetterOrDigit() || line[j] in "_-")) j += 1
                    out.add(if (inValue) TokenKind.NUMBER else TokenKind.TYPE, line.substring(i, j)); i = j; stmtStart = false
                }
                ch.isDigit() -> {
                    var j = i + 1
                    while (j < line.length && (line[j].isLetterOrDigit() || line[j] in ".%")) j += 1
                    out.add(TokenKind.NUMBER, line.substring(i, j)); i = j; stmtStart = false
                }
                ch.isLetter() || ch == '-' || ch == '_' -> {
                    var j = i + 1
                    while (j < line.length && (line[j].isLetterOrDigit() || line[j] in "_-")) j += 1
                    val word = line.substring(i, j)
                    val isProp = stmtStart && line.substring(j).trimStart().startsWith(':')
                    out.add(if (isProp) TokenKind.PROPERTY else if (line.getOrNull(j) == '(') TokenKind.FUNCTION else TokenKind.PLAIN, word)
                    i = j; stmtStart = false
                }
                else -> { out.add(TokenKind.OPERATOR, ch.toString()); i += 1; stmtStart = false }
            }
        }
    }

    private fun lexWords(
        line: String,
        start: Int,
        out: Sink,
        state: State,
        keywords: Set<String>,
        commentPrefix: String,
        @Suppress("UNUSED_PARAMETER") unused: Boolean,
        upperCase: Boolean,
        propertyBeforeEq: Boolean = false,
    ) {
        var i = start
        while (i < line.length) {
            val ch = line[i]
            when {
                ch.isWhitespace() -> { out.add(TokenKind.PLAIN, ch.toString()); i += 1 }
                line.startsWith(commentPrefix, i) -> { out.add(TokenKind.COMMENT, line.substring(i)); return }
                commentPrefix == "//" && line.startsWith("/*", i) -> {
                    val close = line.indexOf("*/", i + 2)
                    if (close == -1) {
                        out.add(TokenKind.COMMENT, line.substring(i))
                        state.block = BlockState.Until("*/", TokenKind.COMMENT, false); return
                    }
                    out.add(TokenKind.COMMENT, line.substring(i, close + 2)); i = close + 2
                }
                ch == '"' || ch == '\'' -> {
                    val (end, _) = readQuoted(line, i, ch, true)
                    out.add(TokenKind.STRING, line.substring(i, end)); i = end
                }
                ch.isDigit() -> {
                    var j = i + 1
                    while (j < line.length && (line[j].isLetterOrDigit() || line[j] in "._")) j += 1
                    out.add(TokenKind.NUMBER, line.substring(i, j)); i = j
                }
                ch.isLetter() || ch == '_' -> {
                    var j = i + 1
                    while (j < line.length && (line[j].isLetterOrDigit() || line[j] == '_')) j += 1
                    val word = line.substring(i, j)
                    val cmp = if (upperCase) word.uppercase() else word
                    val kind = when {
                        cmp in keywords -> TokenKind.KEYWORD
                        propertyBeforeEq && line.substring(j).trimStart().startsWith('=') -> TokenKind.PROPERTY
                        line.getOrNull(j) == '(' -> TokenKind.FUNCTION
                        !upperCase && word[0].isUpperCase() -> TokenKind.TYPE
                        else -> TokenKind.PLAIN
                    }
                    out.add(kind, word); i = j
                }
                else -> { out.add(TokenKind.PLAIN, ch.toString()); i += 1 }
            }
        }
    }
}
