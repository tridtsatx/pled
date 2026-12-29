export type TokenKind =
  | "keyword"
  | "function"
  | "type"
  | "string"
  | "number"
  | "comment"
  | "operator"
  | "property"
  | null;

export interface HighlightToken {
  kind: TokenKind;
  text: string;
}

export type Lang =
  | "json"
  | "ts"
  | "rust"
  | "python"
  | "bash"
  | "yaml"
  | "toml"
  | "sql"
  | "html"
  | "css"
  | "go"
  | "java"
  | "kotlin"
  | "swift"
  | "c"
  | "cpp"
  | "csharp"
  | "ruby"
  | "php"
  | "http"
  | "markdown"
  | "diff";

const MAX_LINE_CHARS = 2000;
const MAX_TOTAL_CHARS = 200_000;

const ALIAS_MAP: Readonly<Record<string, Lang>> = {
  json: "json",
  jsonc: "json",
  json5: "json",
  jsonl: "json",
  ts: "ts",
  tsx: "ts",
  mts: "ts",
  cts: "ts",
  typescript: "ts",
  js: "ts",
  jsx: "ts",
  mjs: "ts",
  cjs: "ts",
  javascript: "ts",
  node: "ts",
  rs: "rust",
  rust: "rust",
  py: "python",
  pyi: "python",
  pyw: "python",
  py3: "python",
  python: "python",
  python3: "python",
  sh: "bash",
  bash: "bash",
  zsh: "bash",
  ksh: "bash",
  shell: "bash",
  bashrc: "bash",
  zshrc: "bash",
  yaml: "yaml",
  yml: "yaml",
  toml: "toml",
  sql: "sql",
  psql: "sql",
  mysql: "sql",
  pgsql: "sql",
  html: "html",
  htm: "html",
  xhtml: "html",
  xml: "html",
  svg: "html",
  xsd: "html",
  xsl: "html",
  xslt: "html",
  plist: "html",
  vue: "html",
  svelte: "html",
  css: "css",
  scss: "css",
  less: "css",
  go: "go",
  golang: "go",
  java: "java",
  kt: "kotlin",
  kts: "kotlin",
  kotlin: "kotlin",
  swift: "swift",
  c: "c",
  h: "c",
  cpp: "cpp",
  cc: "cpp",
  cxx: "cpp",
  hpp: "cpp",
  hh: "cpp",
  hxx: "cpp",
  "c++": "cpp",
  cs: "csharp",
  csharp: "csharp",
  rb: "ruby",
  ruby: "ruby",
  rake: "ruby",
  gemspec: "ruby",
  ru: "ruby",
  php: "php",
  http: "http",
  rest: "http",
  md: "markdown",
  mdx: "markdown",
  markdown: "markdown",
  mdown: "markdown",
  mkd: "markdown",
  diff: "diff",
  patch: "diff",
};

const FILE_NAMES: Readonly<Record<string, Lang>> = {
  ".bashrc": "bash",
  ".bash_profile": "bash",
  ".zshrc": "bash",
  ".zprofile": "bash",
  ".profile": "bash",
  "cargo.lock": "toml",
  pipfile: "toml",
  gemfile: "ruby",
  rakefile: "ruby",
};

const PLAIN_HINTS = new Set(["", "text", "txt", "plain", "plaintext", "output"]);

export function looksLikeJson(content: string): boolean {
  const trimmed = content.trim();
  if (!trimmed) return false;
  const first = trimmed[0];
  if (first !== "{" && first !== "[") return false;
  return trimmed.includes('"') && (trimmed.includes(":") || first === "[");
}

export function detectLang(hint?: string, content?: string): Lang | null {
  const normalized = (hint ?? "").trim().split(/[\s,{]/)[0]?.toLowerCase() ?? "";
  if (normalized && !PLAIN_HINTS.has(normalized)) {
    const fileName = normalized.split(/[/\\]/).pop() ?? normalized;
    if (fileName in FILE_NAMES) return FILE_NAMES[fileName];
    const dot = fileName.lastIndexOf(".");
    if (dot !== -1) {
      const ext = fileName.slice(dot + 1);
      if (ext in ALIAS_MAP) return ALIAS_MAP[ext];
    }
    if (fileName in ALIAS_MAP) return ALIAS_MAP[fileName];
  }
  if (content && PLAIN_HINTS.has(normalized) && looksLikeJson(content)) {
    return "json";
  }
  return null;
}

/** Extracts a language hint for tool output from tool name, title, and body. */
export function inferToolLang(name: string, title: string, body: string): string | undefined {
  const lower = name.toLowerCase();
  if (lower.includes("bash") || lower.includes("shell") || lower.includes("exec")) {
    return looksLikeJson(body) ? "json" : "bash";
  }
  if (
    lower.includes("read") ||
    lower.includes("view") ||
    lower.includes("edit") ||
    lower.includes("write") ||
    lower.includes("patch")
  ) {
    const token = title
      .trim()
      .split(/\s+/)
      .find((part) => /\.[A-Za-z0-9+_-]+$/.test(part.replace(/[:\d]+$/, "")));
    if (token) {
      const cleaned = token.replace(/[:\d]+$/, "");
      if (detectLang(cleaned)) return cleaned;
    }
  }
  return looksLikeJson(body) ? "json" : undefined;
}

const KEYWORDS: Readonly<Record<string, ReadonlySet<string>>> = {
  ts: new Set([
    "abstract", "as", "async", "await", "break", "case", "catch", "class", "const", "continue",
    "debugger", "declare", "default", "delete", "do", "else", "enum", "export", "extends", "false",
    "finally", "for", "from", "function", "get", "if", "implements", "import", "in", "instanceof",
    "interface", "is", "keyof", "let", "namespace", "new", "null", "of", "private", "protected",
    "public", "readonly", "return", "set", "static", "super", "switch", "this", "throw", "true",
    "try", "type", "typeof", "undefined", "var", "while", "with", "yield",
  ]),
  rust: new Set([
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use",
    "where", "while",
  ]),
  python: new Set([
    "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def", "del",
    "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is",
    "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with",
    "yield", "False", "None", "True",
  ]),
  bash: new Set([
    "case", "coproc", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if", "in",
    "select", "then", "time", "until", "while",
  ]),
  yaml: new Set([
    "false", "no", "null", "off", "on", "true", "yes", "~", "Null", "TRUE", "FALSE", "Yes", "No",
    "On", "Off",
  ]),
  toml: new Set(["true", "false"]),
  sql: new Set([
    "ADD", "ALL", "ALTER", "AND", "AS", "ASC", "BEGIN", "BETWEEN", "BY", "CASCADE", "CASE",
    "CHECK", "COLUMN", "COMMIT", "CONSTRAINT", "CREATE", "CROSS", "DATABASE", "DEFAULT", "DELETE",
    "DESC", "DISTINCT", "DROP", "ELSE", "END", "EXCEPT", "EXISTS", "FALSE", "FOREIGN", "FROM",
    "FULL", "GRANT", "GROUP", "HAVING", "IF", "IN", "INDEX", "INNER", "INSERT", "INTERSECT",
    "INTO", "IS", "JOIN", "KEY", "LEFT", "LIKE", "LIMIT", "NOT", "NULL", "OFFSET", "ON", "OR",
    "ORDER", "OUTER", "PRIMARY", "REFERENCES", "REPLACE", "RETURNING", "REVOKE", "RIGHT",
    "ROLLBACK", "SELECT", "SET", "TABLE", "THEN", "TRANSACTION", "TRIGGER", "TRUE", "TRUNCATE",
    "UNION", "UNIQUE", "UPDATE", "USING", "VALUES", "VIEW", "WHEN", "WHERE", "WITH",
  ]),
  clike: new Set([
    "abstract", "as", "async", "await", "bool", "boolean", "break", "case", "catch", "class",
    "const", "continue", "default", "defer", "do", "else", "enum", "extends", "extern", "fallthrough",
    "false", "final", "finally", "for", "fun", "func", "function", "get", "go", "guard", "if",
    "implements", "import", "in", "init", "inline", "interface", "internal", "is", "let", "map",
    "namespace", "new", "nil", "null", "object", "override", "package", "private", "protected",
    "protocol", "public", "range", "return", "sealed", "select", "self", "set", "static", "struct",
    "super", "suspend", "switch", "this", "throw", "throws", "true", "try", "type", "typedef",
    "typeof", "using", "val", "var", "virtual", "void", "when", "where", "while", "yield",
  ]),
  ruby: new Set([
    "alias", "and", "begin", "break", "case", "class", "def", "do", "else", "elsif", "end",
    "ensure", "false", "for", "if", "in", "module", "next", "nil", "not", "or", "private",
    "protected", "public", "raise", "require", "rescue", "return", "self", "super", "then", "true",
    "unless", "until", "when", "while", "yield",
  ]),
  php: new Set([
    "abstract", "and", "array", "as", "break", "case", "catch", "class", "const", "continue",
    "default", "echo", "else", "elseif", "extends", "false", "final", "finally", "fn", "for",
    "foreach", "function", "if", "implements", "include", "interface", "match", "namespace", "new",
    "null", "or", "private", "protected", "public", "readonly", "require", "return", "static",
    "switch", "throw", "trait", "true", "try", "use", "while", "yield",
  ]),
};

const BUILTIN_TYPES: Readonly<Record<string, ReadonlySet<string>>> = {
  ts: new Set([
    "any", "boolean", "never", "number", "object", "string", "symbol", "unknown", "void",
    "Array", "BigInt", "Boolean", "Map", "Number", "Object", "Promise", "Record", "Set", "String",
  ]),
  rust: new Set([
    "Self", "bool", "char", "str", "String", "i8", "i16", "i32", "i64", "i128", "isize", "u8",
    "u16", "u32", "u64", "u128", "usize", "f32", "f64", "Vec", "Box", "Option", "Result", "Rc",
    "Arc", "HashMap", "HashSet", "BTreeMap", "BTreeSet", "VecDeque",
  ]),
  python: new Set([
    "bool", "bytes", "bytearray", "complex", "dict", "float", "frozenset", "int", "list",
    "object", "range", "set", "str", "tuple", "type", "Exception", "BaseException",
  ]),
  sql: new Set([
    "BIGINT", "BIGSERIAL", "BLOB", "BOOLEAN", "BYTEA", "CHAR", "DATE", "DATETIME", "DECIMAL",
    "DOUBLE", "FLOAT", "INT", "INTEGER", "JSON", "JSONB", "NUMERIC", "REAL", "SERIAL", "SMALLINT",
    "TEXT", "TIME", "TIMESTAMP", "TIMESTAMPTZ", "UUID", "VARCHAR",
  ]),
};

const HTTP_METHODS = new Set([
  "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE", "CONNECT",
]);

type BlockState =
  | { kind: "until"; end: string; tok: TokenKind; escape: boolean }
  | { kind: "fence"; char: string; len: number; inner: Lang | null }
  | { kind: "yaml"; indent: number };

interface LexerState {
  block: BlockState | null;
  innerState?: LexerState;
}

class TokenBuilder {
  tokens: HighlightToken[] = [];
  push(kind: TokenKind, text: string) {
    if (!text) return;
    const prev = this.tokens[this.tokens.length - 1];
    if (prev && prev.kind === kind) {
      prev.text += text;
    } else {
      this.tokens.push({ kind, text });
    }
  }
}

function isIdentStart(ch: string): boolean {
  return /[A-Za-z_]/.test(ch);
}

function isIdentCont(ch: string): boolean {
  return /[A-Za-z0-9_]/.test(ch);
}

function isOpChar(ch: string): boolean {
  return /[=+\-*/%&|^!~<>?:;,.@#()[\]{}]/.test(ch);
}

function readQuoted(
  line: string,
  start: number,
  quote: string,
  escape: boolean,
): { end: number; closed: boolean } {
  let i = start + quote.length;
  while (i < line.length) {
    if (escape && line[i] === "\\") {
      i += 2;
      continue;
    }
    if (line.startsWith(quote, i)) {
      return { end: i + quote.length, closed: true };
    }
    i += 1;
  }
  return { end: line.length, closed: false };
}

function readNumber(line: string, start: number, loose: boolean): number {
  let i = start;
  if ((line[i] === "-" || line[i] === "+") && /\d/.test(line[i + 1] ?? "")) {
    i += 1;
  }
  let prev = "";
  while (i < line.length) {
    const ch = line[i];
    const ok = loose
      ? /[A-Za-z0-9_.:+\-]/.test(ch)
      : /[A-Za-z0-9_.]/.test(ch) || ((ch === "+" || ch === "-") && /[eEpP]/.test(prev));
    if (!ok) break;
    prev = ch;
    i += 1;
  }
  return i;
}

function leadingIndent(line: string): number {
  let n = 0;
  for (const ch of line) {
    if (ch === " ") n += 1;
    else if (ch === "\t") n += 4 - (n % 4);
    else break;
  }
  return n;
}

function lexJson(line: string, start: number, out: TokenBuilder, state: LexerState) {
  let i = start;
  while (i < line.length) {
    const ch = line[i];
    if (/\s/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /\s/.test(line[j])) j += 1;
      out.push(null, line.slice(i, j));
      i = j;
    } else if (line.startsWith("//", i)) {
      out.push("comment", line.slice(i));
      return;
    } else if (line.startsWith("/*", i)) {
      const close = line.indexOf("*/", i + 2);
      if (close === -1) {
        out.push("comment", line.slice(i));
        state.block = { kind: "until", end: "*/", tok: "comment", escape: false };
        return;
      }
      out.push("comment", line.slice(i, close + 2));
      i = close + 2;
    } else if (ch === '"' || ch === "'") {
      const { end } = readQuoted(line, i, ch, true);
      const rest = line.slice(end).trimStart();
      const isKey = rest.startsWith(":");
      out.push(isKey ? "property" : "string", line.slice(i, end));
      i = end;
    } else if (/\d/.test(ch) || (ch === "-" && /\d/.test(line[i + 1] ?? ""))) {
      const end = readNumber(line, i, true);
      out.push("number", line.slice(i, end));
      i = end;
    } else if (isIdentStart(ch)) {
      let j = i + 1;
      while (j < line.length && isIdentCont(line[j])) j += 1;
      const word = line.slice(i, j);
      if (word === "true" || word === "false" || word === "null") {
        out.push("keyword", word);
      } else if (line.slice(j).trimStart().startsWith(":")) {
        out.push("property", word);
      } else {
        out.push(null, word);
      }
      i = j;
    } else if ("{}[]:,".includes(ch)) {
      out.push("operator", ch);
      i += 1;
    } else {
      out.push(null, ch);
      i += 1;
    }
  }
}

function lexCLike(
  line: string,
  start: number,
  out: TokenBuilder,
  state: LexerState,
  lang: Lang,
) {
  const kw = KEYWORDS[lang] ?? KEYWORDS.clike;
  const types = BUILTIN_TYPES[lang];
  let i = start;
  while (i < line.length) {
    const ch = line[i];
    if (/\s/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /\s/.test(line[j])) j += 1;
      out.push(null, line.slice(i, j));
      i = j;
    } else if (line.startsWith("//", i) || (lang === "php" && ch === "#")) {
      out.push("comment", line.slice(i));
      return;
    } else if (line.startsWith("/*", i)) {
      const close = line.indexOf("*/", i + 2);
      if (close === -1) {
        out.push("comment", line.slice(i));
        state.block = { kind: "until", end: "*/", tok: "comment", escape: false };
        return;
      }
      out.push("comment", line.slice(i, close + 2));
      i = close + 2;
    } else if (lang === "rust" && ch === "r" && /^r#*"/.test(line.slice(i))) {
      const match = line.slice(i).match(/^r(#*)"/)!;
      const hashes = match[1];
      const endDelim = `"${hashes}`;
      const close = line.indexOf(endDelim, i + match[0].length);
      if (close === -1) {
        out.push("string", line.slice(i));
        state.block = { kind: "until", end: endDelim, tok: "string", escape: false };
        return;
      }
      out.push("string", line.slice(i, close + endDelim.length));
      i = close + endDelim.length;
    } else if (ch === "`" && (lang === "ts" || lang === "go")) {
      const { end, closed } = readQuoted(line, i, "`", lang === "ts");
      out.push("string", line.slice(i, end));
      if (!closed) {
        state.block = { kind: "until", end: "`", tok: "string", escape: lang === "ts" };
        return;
      }
      i = end;
    } else if (ch === '"') {
      const multiline = lang === "rust" || lang === "go";
      const { end, closed } = readQuoted(line, i, '"', true);
      out.push("string", line.slice(i, end));
      if (!closed && multiline) {
        state.block = { kind: "until", end: '"', tok: "string", escape: true };
        return;
      }
      i = end;
    } else if (ch === "'") {
      if (lang === "rust") {
        const rest = line.slice(i + 1);
        if (rest.startsWith("\\")) {
          const close = rest.indexOf("'", 2);
          const end = close === -1 ? line.length : i + 1 + close + 1;
          out.push("string", line.slice(i, end));
          i = end;
        } else {
          const m = rest.match(/^([A-Za-z0-9_]+)('?)/);
          if (m && m[2] === "'" && m[1].length <= 2) {
            out.push("string", line.slice(i, i + m[0].length + 1));
            i += m[0].length + 1;
          } else if (m) {
            out.push("type", line.slice(i, i + m[1].length + 1));
            i += m[1].length + 1;
          } else {
            out.push("operator", ch);
            i += 1;
          }
        }
      } else {
        const { end } = readQuoted(line, i, "'", true);
        out.push("string", line.slice(i, end));
        i = end;
      }
    } else if (/\d/.test(ch)) {
      const end = readNumber(line, i, false);
      out.push("number", line.slice(i, end));
      i = end;
    } else if (isIdentStart(ch) || (lang === "ts" && ch === "$")) {
      let j = i + 1;
      while (j < line.length && isIdentCont(line[j])) j += 1;
      const word = line.slice(i, j);
      const next = line[j] ?? "";
      const isMacro = next === "!" && "([{".includes(line[j + 1] ?? "");
      if (kw.has(word)) out.push("keyword", word);
      else if (isMacro || next === "(") out.push("function", word);
      else if (types?.has(word) || /^[A-Z]/.test(word)) out.push("type", word);
      else out.push(null, word);
      i = j;
    } else if (isOpChar(ch)) {
      let j = i + 1;
      while (j < line.length && isOpChar(line[j])) j += 1;
      out.push("operator", line.slice(i, j));
      i = j;
    } else {
      out.push(null, ch);
      i += 1;
    }
  }
}

function lexPython(line: string, start: number, out: TokenBuilder, state: LexerState) {
  const kw = KEYWORDS.python;
  const types = BUILTIN_TYPES.python;
  let i = start;
  while (i < line.length) {
    const ch = line[i];
    if (/\s/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /\s/.test(line[j])) j += 1;
      out.push(null, line.slice(i, j));
      i = j;
    } else if (ch === "#") {
      out.push("comment", line.slice(i));
      return;
    } else if (ch === "@" && isIdentStart(line[i + 1] ?? "")) {
      let j = i + 1;
      while (j < line.length && isIdentCont(line[j])) j += 1;
      out.push("function", line.slice(i, j));
      i = j;
    } else if (/^[rbfuRBFU]{0,2}("""|'''|"|')/.test(line.slice(i))) {
      const m = line.slice(i).match(/^([rbfuRBFU]{0,2})("""|'''|"|')/)!;
      const delim = m[2];
      const prefixLen = m[1].length;
      const { end, closed } = readQuoted(line, i + prefixLen, delim, true);
      out.push("string", line.slice(i, end));
      if (!closed && delim.length === 3) {
        state.block = { kind: "until", end: delim, tok: "string", escape: true };
        return;
      }
      i = end;
    } else if (/\d/.test(ch)) {
      const end = readNumber(line, i, false);
      out.push("number", line.slice(i, end));
      i = end;
    } else if (isIdentStart(ch)) {
      let j = i + 1;
      while (j < line.length && isIdentCont(line[j])) j += 1;
      const word = line.slice(i, j);
      if (kw.has(word)) out.push("keyword", word);
      else if (line[j] === "(") out.push("function", word);
      else if (types.has(word) || /^[A-Z]/.test(word)) out.push("type", word);
      else out.push(null, word);
      i = j;
    } else if (isOpChar(ch)) {
      let j = i + 1;
      while (j < line.length && isOpChar(line[j])) j += 1;
      out.push("operator", line.slice(i, j));
      i = j;
    } else {
      out.push(null, ch);
      i += 1;
    }
  }
}

function lexBash(line: string, start: number, out: TokenBuilder, state: LexerState) {
  const kw = KEYWORDS.bash;
  let i = start;
  let expectCmd = true;
  while (i < line.length) {
    const ch = line[i];
    if (/\s/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /\s/.test(line[j])) j += 1;
      out.push(null, line.slice(i, j));
      i = j;
    } else if (ch === "#" && (i === 0 || /[\s;|&(]/.test(line[i - 1]))) {
      out.push("comment", line.slice(i));
      return;
    } else if (ch === '"' || ch === "'" || ch === "`") {
      const esc = ch !== "'";
      const { end, closed } = readQuoted(line, i, ch, esc);
      out.push("string", line.slice(i, end));
      if (!closed) {
        state.block = { kind: "until", end: ch, tok: "string", escape: esc };
        return;
      }
      expectCmd = ch === "`";
      i = end;
    } else if (ch === "$") {
      if (line.startsWith("$(", i)) {
        out.push("operator", "$(");
        i += 2;
      } else if (line[i + 1] === "{") {
        const close = line.indexOf("}", i + 2);
        const end = close === -1 ? line.length : close + 1;
        out.push("type", line.slice(i, end));
        i = end;
        expectCmd = false;
      } else {
        let j = i + 1;
        while (j < line.length && isIdentCont(line[j])) j += 1;
        if (j === i + 1 && j < line.length) j += 1;
        out.push("type", line.slice(i, j));
        i = j;
        expectCmd = false;
      }
    } else if ("|;&(){}<>!".includes(ch)) {
      let j = i + 1;
      while (j < line.length && "|;&(){}<>!".includes(line[j])) j += 1;
      out.push("operator", line.slice(i, j));
      i = j;
      expectCmd = true;
    } else if (ch === "-" && /[A-Za-z-]/.test(line[i + 1] ?? "")) {
      let j = i + 1;
      while (j < line.length && /[A-Za-z0-9\-=.]/.test(line[j])) j += 1;
      out.push("keyword", line.slice(i, j));
      i = j;
      expectCmd = false;
    } else if (/\d/.test(ch)) {
      const end = readNumber(line, i, false);
      out.push("number", line.slice(i, end));
      i = end;
      expectCmd = false;
    } else if (isIdentStart(ch)) {
      let j = i + 1;
      while (j < line.length && /[A-Za-z0-9_.\-/]/.test(line[j])) j += 1;
      const word = line.slice(i, j);
      if (line[j] === "=") {
        out.push("type", word);
      } else if (kw.has(word)) {
        out.push("keyword", word);
        expectCmd = ["if", "elif", "else", "then", "while", "until", "do", "function", "time"].includes(word);
      } else if (expectCmd) {
        out.push("function", word);
        expectCmd = false;
      } else {
        out.push(null, word);
        expectCmd = false;
      }
      i = j;
    } else {
      out.push(null, ch);
      i += 1;
    }
  }
}

function lexYaml(line: string, start: number, out: TokenBuilder, state: LexerState) {
  const indent = leadingIndent(line);
  const kw = KEYWORDS.yaml;
  let i = start;
  while (i < line.length) {
    const ch = line[i];
    if (/\s/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /\s/.test(line[j])) j += 1;
      out.push(null, line.slice(i, j));
      i = j;
    } else if (ch === "#" && (i === 0 || /[\s:]/.test(line[i - 1]))) {
      out.push("comment", line.slice(i));
      return;
    } else if ((line.startsWith("---", i) || line.startsWith("...", i)) && !line.slice(0, i).trim()) {
      out.push("operator", line.slice(i, i + 3));
      i += 3;
    } else if (ch === "|" || ch === ">") {
      const m = line.slice(i).match(/^([|>\-+0-9]+)/)!;
      const tail = line.slice(i + m[0].length).trimStart();
      if (!tail || tail.startsWith("#")) {
        out.push("operator", m[0]);
        state.block = { kind: "yaml", indent };
        i += m[0].length;
      } else {
        out.push("operator", ch);
        i += 1;
      }
    } else if (ch === '"' || ch === "'") {
      const { end } = readQuoted(line, i, ch, ch === '"');
      out.push("string", line.slice(i, end));
      i = end;
    } else if (ch === "-" && (line[i + 1] === " " || i + 1 === line.length)) {
      out.push("operator", "-");
      i += 1;
    } else if (/\d/.test(ch) || (ch === "-" && /\d/.test(line[i + 1] ?? ""))) {
      const end = readNumber(line, i, true);
      out.push("number", line.slice(i, end));
      i = end;
    } else if (isIdentStart(ch)) {
      let j = i + 1;
      while (j < line.length && /[A-Za-z0-9_\-]/.test(line[j])) j += 1;
      const word = line.slice(i, j);
      const rest = line.slice(j);
      const isKey = /^:\s|^:$|^:\t|^:[[{,]/.test(rest) || /^\s+:\s|^\s+:$/.test(rest);
      if (isKey) out.push("property", word);
      else if (kw.has(word)) out.push("keyword", word);
      else out.push(null, word);
      i = j;
    } else if (":,{}[]?&*!@`".includes(ch)) {
      out.push("operator", ch);
      i += 1;
    } else {
      out.push(null, ch);
      i += 1;
    }
  }
}

function lexToml(line: string, start: number, out: TokenBuilder, state: LexerState) {
  let i = start;
  while (i < line.length) {
    const ch = line[i];
    if (/\s/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /\s/.test(line[j])) j += 1;
      out.push(null, line.slice(i, j));
      i = j;
    } else if (ch === "#") {
      out.push("comment", line.slice(i));
      return;
    } else if (line.startsWith('"""', i) || line.startsWith("'''", i)) {
      const delim = line.slice(i, i + 3);
      const { end, closed } = readQuoted(line, i, delim, delim === '"""');
      out.push("string", line.slice(i, end));
      if (!closed) {
        state.block = { kind: "until", end: delim, tok: "string", escape: delim === '"""' };
        return;
      }
      i = end;
    } else if (ch === '"' || ch === "'") {
      const { end } = readQuoted(line, i, ch, ch === '"');
      out.push("string", line.slice(i, end));
      i = end;
    } else if (ch === "[" && !line.slice(0, i).trim()) {
      const close = line.indexOf("]", i + 1);
      const end = close === -1 ? line.length : close + 1;
      out.push("type", line.slice(i, end));
      i = end;
    } else if (/\d/.test(ch)) {
      const end = readNumber(line, i, true);
      out.push("number", line.slice(i, end));
      i = end;
    } else if (isIdentStart(ch) || ch === "-") {
      let j = i + 1;
      while (j < line.length && /[A-Za-z0-9_\-]/.test(line[j])) j += 1;
      const word = line.slice(i, j);
      if (KEYWORDS.toml.has(word)) out.push("keyword", word);
      else if (line.slice(j).trimStart().startsWith("=") && !line.slice(0, i).includes("=")) {
        out.push("property", word);
      } else out.push(null, word);
      i = j;
    } else if ("=.,{}[]".includes(ch)) {
      out.push("operator", ch);
      i += 1;
    } else {
      out.push(null, ch);
      i += 1;
    }
  }
}

function lexSql(line: string, start: number, out: TokenBuilder, state: LexerState) {
  let i = start;
  while (i < line.length) {
    const ch = line[i];
    if (/\s/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /\s/.test(line[j])) j += 1;
      out.push(null, line.slice(i, j));
      i = j;
    } else if (line.startsWith("--", i)) {
      out.push("comment", line.slice(i));
      return;
    } else if (line.startsWith("/*", i)) {
      const close = line.indexOf("*/", i + 2);
      if (close === -1) {
        out.push("comment", line.slice(i));
        state.block = { kind: "until", end: "*/", tok: "comment", escape: false };
        return;
      }
      out.push("comment", line.slice(i, close + 2));
      i = close + 2;
    } else if (ch === "'" || ch === '"' || ch === "`") {
      const { end, closed } = readQuoted(line, i, ch, false);
      out.push("string", line.slice(i, end));
      if (!closed && ch === "'") {
        state.block = { kind: "until", end: "'", tok: "string", escape: false };
        return;
      }
      i = end;
    } else if (/\d/.test(ch)) {
      const end = readNumber(line, i, false);
      out.push("number", line.slice(i, end));
      i = end;
    } else if (isIdentStart(ch)) {
      let j = i + 1;
      while (j < line.length && isIdentCont(line[j])) j += 1;
      const word = line.slice(i, j);
      const upper = word.toUpperCase();
      if (KEYWORDS.sql.has(upper)) out.push("keyword", word);
      else if (BUILTIN_TYPES.sql.has(upper)) out.push("type", word);
      else if (line[j] === "(") out.push("function", word);
      else out.push(null, word);
      i = j;
    } else if (isOpChar(ch)) {
      out.push("operator", ch);
      i += 1;
    } else {
      out.push(null, ch);
      i += 1;
    }
  }
}

function lexRuby(line: string, start: number, out: TokenBuilder, state: LexerState) {
  if (start === 0 && line.startsWith("=begin")) {
    out.push("comment", line);
    state.block = { kind: "until", end: "=end", tok: "comment", escape: false };
    return;
  }
  let i = start;
  while (i < line.length) {
    const ch = line[i];
    if (/\s/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /\s/.test(line[j])) j += 1;
      out.push(null, line.slice(i, j));
      i = j;
    } else if (ch === "#") {
      out.push("comment", line.slice(i));
      return;
    } else if (ch === '"' || ch === "'" || ch === "`") {
      const { end } = readQuoted(line, i, ch, true);
      out.push("string", line.slice(i, end));
      i = end;
    } else if (ch === ":" && isIdentStart(line[i + 1] ?? "")) {
      let j = i + 1;
      while (j < line.length && isIdentCont(line[j])) j += 1;
      out.push("number", line.slice(i, j));
      i = j;
    } else if (/\d/.test(ch)) {
      const end = readNumber(line, i, false);
      out.push("number", line.slice(i, end));
      i = end;
    } else if (isIdentStart(ch)) {
      let j = i + 1;
      while (j < line.length && isIdentCont(line[j])) j += 1;
      if ((line[j] === "?" || line[j] === "!") && !line.startsWith("!=", j)) j += 1;
      const word = line.slice(i, j);
      if (KEYWORDS.ruby.has(word)) out.push("keyword", word);
      else if (line[j] === "(") out.push("function", word);
      else if (/^[A-Z]/.test(word)) out.push("type", word);
      else out.push(null, word);
      i = j;
    } else if (isOpChar(ch)) {
      out.push("operator", ch);
      i += 1;
    } else {
      out.push(null, ch);
      i += 1;
    }
  }
}

function lexHtml(line: string, start: number, out: TokenBuilder, state: LexerState) {
  let i = start;
  while (i < line.length) {
    if (line.startsWith("<!--", i)) {
      const close = line.indexOf("-->", i + 4);
      if (close === -1) {
        out.push("comment", line.slice(i));
        state.block = { kind: "until", end: "-->", tok: "comment", escape: false };
        return;
      }
      out.push("comment", line.slice(i, close + 3));
      i = close + 3;
      continue;
    }
    const lt = line.indexOf("<", i);
    if (lt === -1) {
      out.push(null, line.slice(i));
      return;
    }
    if (lt > i) out.push(null, line.slice(i, lt));
    const tagMatch = line.slice(lt).match(/^<\/?([A-Za-z][A-Za-z0-9\-:.]*|![A-Za-z]+)/);
    if (!tagMatch) {
      out.push(null, "<");
      i = lt + 1;
      continue;
    }
    const isClose = line[lt + 1] === "/";
    out.push("operator", isClose ? "</" : "<");
    out.push("keyword", tagMatch[1]);
    i = lt + tagMatch[0].length;
    while (i < line.length) {
      const ch = line[i];
      if (/\s/.test(ch)) {
        let j = i + 1;
        while (j < line.length && /\s/.test(line[j])) j += 1;
        out.push(null, line.slice(i, j));
        i = j;
      } else if (line.startsWith("/>", i)) {
        out.push("operator", "/>");
        i += 2;
        break;
      } else if (ch === ">") {
        out.push("operator", ">");
        i += 1;
        break;
      } else if (ch === "=") {
        out.push("operator", "=");
        i += 1;
      } else if (ch === '"' || ch === "'") {
        const { end } = readQuoted(line, i, ch, false);
        out.push("string", line.slice(i, end));
        i = end;
      } else {
        let j = i + 1;
        while (j < line.length && !/[\s=/>"']/.test(line[j])) j += 1;
        out.push("type", line.slice(i, j));
        i = j;
      }
    }
  }
}

function lexCss(line: string, start: number, out: TokenBuilder, state: LexerState) {
  let i = start;
  let stmtStart = true;
  let inValue = false;
  while (i < line.length) {
    const ch = line[i];
    if (/\s/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /\s/.test(line[j])) j += 1;
      out.push(null, line.slice(i, j));
      i = j;
    } else if (line.startsWith("/*", i)) {
      const close = line.indexOf("*/", i + 2);
      if (close === -1) {
        out.push("comment", line.slice(i));
        state.block = { kind: "until", end: "*/", tok: "comment", escape: false };
        return;
      }
      out.push("comment", line.slice(i, close + 2));
      i = close + 2;
    } else if (line.startsWith("//", i) && line[i - 1] !== ":") {
      out.push("comment", line.slice(i));
      return;
    } else if (ch === '"' || ch === "'") {
      const { end } = readQuoted(line, i, ch, true);
      out.push("string", line.slice(i, end));
      i = end;
      stmtStart = false;
    } else if (ch === "@" && isIdentStart(line[i + 1] ?? "")) {
      let j = i + 1;
      while (j < line.length && /[A-Za-z0-9_\-]/.test(line[j])) j += 1;
      out.push("keyword", line.slice(i, j));
      i = j;
      stmtStart = false;
    } else if ("{};".includes(ch)) {
      out.push("operator", ch);
      i += 1;
      stmtStart = true;
      inValue = false;
    } else if (ch === ":") {
      out.push("operator", ":");
      i += 1;
      if (!inValue && stmtStart === false) inValue = true;
    } else if (ch === "#" && /[A-Fa-f0-9]{3,8}/.test(line.slice(i + 1))) {
      let j = i + 1;
      while (j < line.length && /[A-Za-z0-9_\-]/.test(line[j])) j += 1;
      out.push(inValue ? "number" : "type", line.slice(i, j));
      i = j;
      stmtStart = false;
    } else if (/\d/.test(ch) || (ch === "." && /\d/.test(line[i + 1] ?? ""))) {
      const m = line.slice(i).match(/^\d*\.?\d+(?:[a-zA-Z%]+)?/)!;
      out.push("number", m[0]);
      i += m[0].length;
      stmtStart = false;
    } else if (ch === "." && isIdentStart(line[i + 1] ?? "")) {
      let j = i + 1;
      while (j < line.length && /[A-Za-z0-9_\-]/.test(line[j])) j += 1;
      out.push("type", line.slice(i, j));
      i = j;
      stmtStart = false;
    } else if (/[A-Za-z_\-]/.test(ch)) {
      let j = i + 1;
      while (j < line.length && /[A-Za-z0-9_\-]/.test(line[j])) j += 1;
      const word = line.slice(i, j);
      const rest = line.slice(j).trimStart();
      if (stmtStart && rest.startsWith(":") && !rest.split(/[;}]/)[0].includes("{")) {
        out.push("property", word);
      } else if (line[j] === "(") {
        out.push("function", word);
      } else {
        out.push(null, word);
      }
      i = j;
      stmtStart = false;
    } else {
      out.push("operator", ch);
      i += 1;
      stmtStart = false;
    }
  }
}

function lexHttp(line: string, start: number, out: TokenBuilder, state: LexerState) {
  let i = start;
  while (i < line.length && /\s/.test(line[i])) i += 1;
  if (i > start) out.push(null, line.slice(start, i));
  if (i >= line.length) return;
  const rest = line.slice(i);
  if (rest.startsWith("###") || rest.startsWith("#") || rest.startsWith("//")) {
    out.push("comment", rest);
    return;
  }
  const statusMatch = rest.match(/^(HTTP\/[\d.]+)(\s+)(\d{3})(.*)$/);
  if (statusMatch) {
    out.push("keyword", statusMatch[1]);
    out.push(null, statusMatch[2]);
    out.push("number", statusMatch[3]);
    if (statusMatch[4]) out.push("type", statusMatch[4]);
    return;
  }
  const reqMatch = rest.match(/^([A-Z]+)(\s+)(\S+)(\s+HTTP\/([\d.]+))?(.*)$/);
  if (reqMatch && HTTP_METHODS.has(reqMatch[1])) {
    out.push("keyword", reqMatch[1]);
    out.push(null, reqMatch[2]);
    // Highlight {var} placeholders inside URL target.
    const target = reqMatch[3];
    let p = 0;
    while (p < target.length) {
      const open = target.indexOf("{", p);
      if (open === -1) {
        out.push(null, target.slice(p));
        break;
      }
      if (open > p) out.push(null, target.slice(p, open));
      const close = target.indexOf("}", open + 1);
      if (close === -1) {
        out.push(null, target.slice(open));
        break;
      }
      out.push("type", target.slice(open, close + 1));
      p = close + 1;
    }
    if (reqMatch[4]) {
      const ws = reqMatch[4].match(/^\s+/)?.[0] ?? "";
      out.push(null, ws);
      out.push("keyword", "HTTP/");
      out.push("number", reqMatch[5]);
    }
    if (reqMatch[6]) out.push(null, reqMatch[6]);
    return;
  }
  const headerMatch = rest.match(/^([A-Za-z0-9\-]+)(:)(.*)$/);
  if (headerMatch) {
    out.push("function", headerMatch[1]);
    out.push("operator", headerMatch[2]);
    out.push(null, headerMatch[3]);
    return;
  }
  lexJson(line, i, out, state);
}

function findExactBackticks(text: string, n: number): number {
  let i = 0;
  while (i < text.length) {
    if (text[i] === "`") {
      let j = i;
      while (j < text.length && text[j] === "`") j += 1;
      if (j - i === n) return i;
      i = j;
    } else {
      i += 1;
    }
  }
  return -1;
}

function lexMarkdown(line: string, out: TokenBuilder, state: LexerState) {
  let i = 0;
  while (i < line.length && (line[i] === " " || line[i] === "\t")) i += 1;
  if (i > 0) out.push(null, line.slice(0, i));
  const rest = line.slice(i);
  const fenceMatch = rest.match(/^(`{3,}|~{3,})(\s*)([^\s`~]*.*)?$/);
  if (fenceMatch && (fenceMatch[1][0] === "~" || !(fenceMatch[3] ?? "").includes("`"))) {
    out.push("operator", fenceMatch[1]);
    if (fenceMatch[2]) out.push(null, fenceMatch[2]);
    const info = (fenceMatch[3] ?? "").trim();
    if (fenceMatch[3]) out.push("type", fenceMatch[3]);
    state.block = {
      kind: "fence",
      char: fenceMatch[1][0],
      len: fenceMatch[1].length,
      inner: info ? detectLang(info) : null,
    };
    state.innerState = { block: null };
    return;
  }
  const headingMatch = rest.match(/^(#{1,6})(\s+.*)$/);
  if (headingMatch) {
    out.push("keyword", headingMatch[1]);
    out.push("type", headingMatch[2]);
    return;
  }
  while (i < line.length) {
    const ch = line[i];
    if (ch === "`") {
      let j = i;
      while (j < line.length && line[j] === "`") j += 1;
      const n = j - i;
      const close = findExactBackticks(line.slice(j), n);
      if (close !== -1) {
        out.push("string", line.slice(i, j + close + n));
        i = j + close + n;
      } else {
        out.push(null, line.slice(i, j));
        i = j;
      }
    } else if ((ch === "*" || ch === "_") && line[i + 1] === ch) {
      const prevOk = ch !== "_" || !/[A-Za-z0-9]/.test(line[i - 1] ?? "");
      const after = line.slice(i + 2);
      if (prevOk && after.length > 0 && !/\s/.test(after[0])) {
        const close = after.indexOf(ch + ch);
        if (close > 0 && !/\s/.test(after[close - 1])) {
          const nextOk = ch !== "_" || !/[A-Za-z0-9]/.test(after[close + 2] ?? "");
          if (nextOk) {
            out.push("type", line.slice(i, i + 2 + close + 2));
            i = i + 2 + close + 2;
            continue;
          }
        }
      }
      out.push(null, ch + ch);
      i += 2;
    } else if (ch === "*" || ch === "_") {
      const prevOk = ch !== "_" || !/[A-Za-z0-9]/.test(line[i - 1] ?? "");
      const after = line.slice(i + 1);
      if (prevOk && after.length > 0 && !/\s/.test(after[0])) {
        let close = -1;
        for (let k = 1; k < after.length; k += 1) {
          if (after[k] === ch && after[k - 1] !== ch && after[k + 1] !== ch && !/\s/.test(after[k - 1])) {
            const nextOk = ch !== "_" || !/[A-Za-z0-9]/.test(after[k + 1] ?? "");
            if (nextOk) {
              close = k;
              break;
            }
          }
        }
        if (close !== -1) {
          out.push("type", line.slice(i, i + 1 + close + 1));
          i = i + 1 + close + 1;
          continue;
        }
      }
      out.push(null, ch);
      i += 1;
    } else if (ch === "[") {
      const close = line.indexOf("]", i + 1);
      if (close !== -1) {
        out.push("function", line.slice(i, close + 1));
        i = close + 1;
        if (line[i] === "(") {
          const pClose = line.indexOf(")", i + 1);
          if (pClose !== -1) {
            out.push("string", line.slice(i, pClose + 1));
            i = pClose + 1;
          }
        }
      } else {
        out.push(null, ch);
        i += 1;
      }
    } else {
      out.push(null, ch);
      i += 1;
    }
  }
}

function lexDiff(line: string, out: TokenBuilder) {
  if (line.startsWith("+++ ") || line.startsWith("--- ") || line.startsWith("diff --git ")) {
    out.push("operator", line);
  } else if (line.startsWith("@@")) {
    out.push("type", line);
  } else if (line.startsWith("+")) {
    out.push("string", line);
  } else if (line.startsWith("-")) {
    out.push("keyword", line);
  } else {
    out.push(null, line);
  }
}

function lexLineWithLang(line: string, lang: Lang, state: LexerState): HighlightToken[] {
  if (line.length > MAX_LINE_CHARS) {
    return [{ kind: null, text: line }];
  }
  const out = new TokenBuilder();
  let pos = 0;

  if (state.block) {
    const blk = state.block;
    if (blk.kind === "fence") {
      const trimmed = line.replace(/^[ \t]+/, "");
      const wsLen = line.length - trimmed.length;
      let run = 0;
      while (run < trimmed.length && trimmed[run] === blk.char) run += 1;
      if (run >= blk.len && !trimmed.slice(run).trim()) {
        if (wsLen > 0) out.push(null, line.slice(0, wsLen));
        out.push("operator", trimmed.slice(0, run));
        if (run < trimmed.length) out.push(null, trimmed.slice(run));
        state.block = null;
        state.innerState = undefined;
        return out.tokens;
      }
      if (blk.inner) {
        const innerState = state.innerState ?? { block: null };
        state.innerState = innerState;
        return lexLineWithLang(line, blk.inner, innerState);
      }
      return [{ kind: null, text: line }];
    }
    if (blk.kind === "yaml") {
      if (!line.trim() || leadingIndent(line) > blk.indent) {
        return [{ kind: "string", text: line }];
      }
      state.block = null;
    } else if (blk.kind === "until") {
      let i = 0;
      let closed = false;
      while (i < line.length) {
        if (blk.escape && line[i] === "\\") {
          i += 2;
          continue;
        }
        if (line.startsWith(blk.end, i)) {
          i += blk.end.length;
          closed = true;
          break;
        }
        i += 1;
      }
      out.push(blk.tok, line.slice(0, i));
      if (!closed) return out.tokens;
      state.block = null;
      pos = i;
    }
  }

  switch (lang) {
    case "json":
      lexJson(line, pos, out, state);
      break;
    case "python":
      lexPython(line, pos, out, state);
      break;
    case "bash":
      lexBash(line, pos, out, state);
      break;
    case "yaml":
      lexYaml(line, pos, out, state);
      break;
    case "toml":
      lexToml(line, pos, out, state);
      break;
    case "sql":
      lexSql(line, pos, out, state);
      break;
    case "ruby":
      lexRuby(line, pos, out, state);
      break;
    case "html":
      lexHtml(line, pos, out, state);
      break;
    case "css":
      lexCss(line, pos, out, state);
      break;
    case "http":
      lexHttp(line, pos, out, state);
      break;
    case "markdown":
      lexMarkdown(line, out, state);
      break;
    case "diff":
      lexDiff(line, out);
      break;
    default:
      lexCLike(line, pos, out, state, lang);
      break;
  }

  return out.tokens;
}

/**
 * Tokenizes `code` into per-line syntax tokens. Never returns HTML — consumers render
 * each token as a React element so XSS remains impossible by construction.
 */
export function highlightCode(code: string, langHint?: string): HighlightToken[][] {
  const lines = code.split("\n");
  if (code.length > MAX_TOTAL_CHARS) {
    return lines.map((line) => [{ kind: null, text: line }]);
  }
  const lang = detectLang(langHint, code);
  if (!lang) {
    return lines.map((line) => [{ kind: null, text: line }]);
  }
  const state: LexerState = { block: null };
  return lines.map((line) => lexLineWithLang(line, lang, state));
}
