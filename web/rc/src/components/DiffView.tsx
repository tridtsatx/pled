// Desktop-parity unified diff viewer ported from
// crates/pled-harness-gui/src/widgets/{diff_model,diff_inline,diff_render}.rs.

import { useMemo, type ReactNode } from "react";
import { detectLang, highlightCode, type HighlightToken, type Lang } from "../syntax/highlight";

export type DiffRowKind = "context" | "add" | "remove";

export interface CharRange {
  start: number;
  end: number;
}

export interface DiffRow {
  kind: DiffRowKind;
  oldLine: number | null;
  newLine: number | null;
  text: string;
  tokens: HighlightToken[];
  wordMarks: CharRange[];
}

export interface DiffHunk {
  header: string;
  filePath: string | null;
  oldStart: number;
  newStart: number;
  rows: DiffRow[];
}

export interface ParsedUnifiedDiff {
  filePath: string | null;
  hunks: DiffHunk[];
  hasOldNumbers: boolean;
  hasNewNumbers: boolean;
}

const HUNK_HEADER_RE = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;
const INLINE_WORD_MAX_CHARS = 2000;
const MAX_LCS_CELLS = 200_000;
const MAX_WORD_DIFF_PAIRS = 200;
const MAX_WORD_DIFF_FALLBACK_PAIRS = 500;
const MAX_WORD_DIFF_CHARS = 40_000;

interface WordDiffBudget {
  lcsPairsLeft: number;
  fallbackPairsLeft: number;
  charsLeft: number;
}

/** Detects whether a text block looks like a unified diff (including single-hunk pure add/del). */
export function looksLikeUnifiedDiff(text: string): boolean {
  const lines = text.split("\n", 81);
  const limit = Math.min(lines.length, 80);
  let markers = 0;
  let sawHunkHeader = false;
  let sawChangeAfterHeader = false;

  for (let i = 0; i < limit; i += 1) {
    const raw = lines[i];
    const line = raw.endsWith("\r") ? raw.slice(0, -1) : raw;
    if (HUNK_HEADER_RE.test(line)) {
      markers += 1;
      sawHunkHeader = true;
    } else if (
      line.startsWith("+++ ") ||
      line.startsWith("--- ") ||
      line.startsWith("diff --git ")
    ) {
      markers += 1;
    } else if (sawHunkHeader && (line.startsWith("+") || line.startsWith("-"))) {
      sawChangeAfterHeader = true;
    }
  }

  return markers >= 2 || (sawHunkHeader && sawChangeAfterHeader);
}

function cleanDiffPath(raw: string): string | null {
  const trimmed = raw.trim().split("\t", 1)[0]?.trim() ?? "";
  if (!trimmed || trimmed === "/dev/null") return null;
  if (trimmed.startsWith("a/") || trimmed.startsWith("b/")) {
    return trimmed.slice(2);
  }
  return trimmed;
}

function extractExplicitPathToken(explicitPath?: string): string | null {
  if (!explicitPath) return null;
  const trimmed = explicitPath.trim();
  if (!trimmed) return null;
  // Whole string may already be a clean path (possibly with spaces).
  if (!/^(edit|write|patch|update|create|delete|modify|read|view|diff)\s+/i.test(trimmed)) {
    const base = trimmed.split(/[/\\]/).pop() ?? "";
    if (/\.[A-Za-z0-9]+$/.test(base)) return trimmed;
  }
  // Otherwise extract the last token ending in a file extension (e.g. "Edit src/foo.py").
  const tokens = trimmed.split(/\s+/);
  for (let i = tokens.length - 1; i >= 0; i -= 1) {
    const cleaned = tokens[i].replace(/^['"`(]+|['"`),:;]+$/g, "");
    const base = cleaned.split(/[/\\]/).pop() ?? "";
    if (/\.[A-Za-z0-9]+$/.test(base)) return cleaned;
  }
  return null;
}

function parseGitHeaderPath(line: string): string | null {
  const rest = line.slice("diff --git ".length).trim();
  const bMatch = rest.match(/\s+b\/(.+)$/);
  if (bMatch) return cleanDiffPath(`b/${bMatch[1]}`);
  const parts = rest.split(/\s+/);
  if (parts.length >= 2) {
    return cleanDiffPath(parts[1]) ?? cleanDiffPath(parts[0]);
  }
  return null;
}

/** Extracts a file path from explicit hint or unified diff headers (`+++`, `---`, `diff --git`). */
export function extractDiffFilePath(text: string, explicitPath?: string): string | null {
  let plusPath: string | null = null;
  let minusPath: string | null = null;
  let gitPath: string | null = null;

  for (const raw of text.split("\n", 41).slice(0, 40)) {
    const line = raw.endsWith("\r") ? raw.slice(0, -1) : raw;
    if (line.startsWith("+++ ")) {
      const candidate = cleanDiffPath(line.slice(4));
      if (candidate) plusPath = candidate;
    } else if (line.startsWith("--- ")) {
      const candidate = cleanDiffPath(line.slice(4));
      if (candidate) minusPath = candidate;
    } else if (line.startsWith("diff --git ")) {
      const candidate = parseGitHeaderPath(line);
      if (candidate) gitPath = candidate;
    } else if (HUNK_HEADER_RE.test(line)) {
      break;
    }
  }

  return plusPath ?? minusPath ?? gitPath ?? extractExplicitPathToken(explicitPath);
}

function parseHunkHeader(
  line: string,
): { oldStart: number; oldCount: number; newStart: number; newCount: number } | null {
  const match = line.match(HUNK_HEADER_RE);
  if (!match) return null;
  return {
    oldStart: Number.parseInt(match[1], 10),
    oldCount: match[2] === undefined ? 1 : Number.parseInt(match[2], 10),
    newStart: Number.parseInt(match[3], 10),
    newCount: match[4] === undefined ? 1 : Number.parseInt(match[4], 10),
  };
}

// ---------------------------------------------------------------------------
// Intra-line word marks (port of diff_inline.rs)
// ---------------------------------------------------------------------------

interface InlineToken {
  text: string;
  start: number;
  end: number;
  nonWhitespace: boolean;
}

function isWordChar(ch: string): boolean {
  return /[A-Za-z0-9_]/.test(ch);
}

function tokenizeInline(s: string): InlineToken[] {
  const out: InlineToken[] = [];
  let i = 0;
  while (i < s.length) {
    if (isWordChar(s[i])) {
      let end = i + 1;
      while (end < s.length && isWordChar(s[end])) end += 1;
      out.push({ text: s.slice(i, end), start: i, end, nonWhitespace: true });
      i = end;
    } else {
      const ch = s[i];
      out.push({ text: ch, start: i, end: i + 1, nonWhitespace: !/\s/.test(ch) });
      i += 1;
    }
  }
  return out;
}

function pushMergedRange(list: CharRange[], start: number, end: number): void {
  if (end <= start) return;
  const last = list[list.length - 1];
  if (last && last.end === start) {
    last.end = end;
    return;
  }
  list.push({ start, end });
}

function fallbackPrefixSuffixMarks(oldStr: string, newStr: string): [CharRange[], CharRange[]] {
  let prefix = 0;
  const minLen = Math.min(oldStr.length, newStr.length);
  while (prefix < minLen && oldStr[prefix] === newStr[prefix]) prefix += 1;

  let suffix = 0;
  const maxSuffix = minLen - prefix;
  while (
    suffix < maxSuffix &&
    oldStr[oldStr.length - 1 - suffix] === newStr[newStr.length - 1 - suffix]
  ) {
    suffix += 1;
  }

  if (prefix === 0 && suffix === 0) return [[], []];
  const oldEnd = oldStr.length - suffix;
  const newEnd = newStr.length - suffix;
  return [
    prefix < oldEnd ? [{ start: prefix, end: oldEnd }] : [],
    prefix < newEnd ? [{ start: prefix, end: newEnd }] : [],
  ];
}

/** Computes sorted non-overlapping word-level changed ranges for a paired `-`/`+` line. */
export function computeWordMarks(oldStr: string, newStr: string): [CharRange[], CharRange[]] {
  if (oldStr === newStr || !oldStr || !newStr) return [[], []];
  if (oldStr.length > INLINE_WORD_MAX_CHARS || newStr.length > INLINE_WORD_MAX_CHARS) {
    return fallbackPrefixSuffixMarks(oldStr, newStr);
  }

  const oldTokens = tokenizeInline(oldStr);
  const newTokens = tokenizeInline(newStr);
  const n = oldTokens.length;
  const m = newTokens.length;
  if (n * m > MAX_LCS_CELLS) {
    return fallbackPrefixSuffixMarks(oldStr, newStr);
  }

  // Trim identical leading/trailing tokens first so the DP grid stays tiny in practice.
  let head = 0;
  while (head < n && head < m && oldTokens[head].text === newTokens[head].text) head += 1;
  let tail = 0;
  while (
    tail < n - head &&
    tail < m - head &&
    oldTokens[n - 1 - tail].text === newTokens[m - 1 - tail].text
  ) {
    tail += 1;
  }

  const oldMidLen = n - head - tail;
  const newMidLen = m - head - tail;
  let hasAnchor = false;
  for (let i = 0; i < head; i += 1) {
    if (oldTokens[i].nonWhitespace) hasAnchor = true;
  }
  for (let i = 0; i < tail; i += 1) {
    if (oldTokens[n - 1 - i].nonWhitespace) hasAnchor = true;
  }

  const oldMarks: CharRange[] = [];
  const newMarks: CharRange[] = [];

  if (oldMidLen === 0 || newMidLen === 0) {
    for (let i = head; i < n - tail; i += 1) {
      pushMergedRange(oldMarks, oldTokens[i].start, oldTokens[i].end);
    }
    for (let j = head; j < m - tail; j += 1) {
      pushMergedRange(newMarks, newTokens[j].start, newTokens[j].end);
    }
    return hasAnchor ? [oldMarks, newMarks] : [[], []];
  }

  // Classic LCS DP over trimmed middle slice.
  const stride = newMidLen + 1;
  const dp = new Uint16Array((oldMidLen + 1) * stride);
  for (let i = oldMidLen - 1; i >= 0; i -= 1) {
    const aText = oldTokens[head + i].text;
    for (let j = newMidLen - 1; j >= 0; j -= 1) {
      const idx = i * stride + j;
      if (aText === newTokens[head + j].text) {
        dp[idx] = dp[(i + 1) * stride + (j + 1)] + 1;
      } else {
        const down = dp[(i + 1) * stride + j];
        const right = dp[i * stride + (j + 1)];
        dp[idx] = down >= right ? down : right;
      }
    }
  }

  let i = 0;
  let j = 0;
  while (i < oldMidLen && j < newMidLen) {
    if (oldTokens[head + i].text === newTokens[head + j].text) {
      if (oldTokens[head + i].nonWhitespace) hasAnchor = true;
      i += 1;
      j += 1;
    } else if (dp[(i + 1) * stride + j] >= dp[i * stride + (j + 1)]) {
      pushMergedRange(oldMarks, oldTokens[head + i].start, oldTokens[head + i].end);
      i += 1;
    } else {
      pushMergedRange(newMarks, newTokens[head + j].start, newTokens[head + j].end);
      j += 1;
    }
  }
  while (i < oldMidLen) {
    pushMergedRange(oldMarks, oldTokens[head + i].start, oldTokens[head + i].end);
    i += 1;
  }
  while (j < newMidLen) {
    pushMergedRange(newMarks, newTokens[head + j].start, newTokens[head + j].end);
    j += 1;
  }

  return hasAnchor ? [oldMarks, newMarks] : [[], []];
}

function annotateWordMarks(rows: DiffRow[], budget: WordDiffBudget): void {
  let i = 0;
  while (i < rows.length) {
    if (rows[i].kind !== "remove") {
      i += 1;
      continue;
    }
    const delStart = i;
    while (i < rows.length && rows[i].kind === "remove") i += 1;
    const addStart = i;
    while (i < rows.length && rows[i].kind === "add") i += 1;
    const pairCount = Math.min(addStart - delStart, i - addStart);
    for (let k = 0; k < pairCount; k += 1) {
      const oldText = rows[delStart + k].text;
      const newText = rows[addStart + k].text;
      const pairChars = oldText.length + newText.length;
      if (budget.lcsPairsLeft > 0 && budget.charsLeft >= pairChars) {
        budget.lcsPairsLeft -= 1;
        budget.charsLeft -= pairChars;
        const [oldMarks, newMarks] = computeWordMarks(oldText, newText);
        rows[delStart + k].wordMarks = oldMarks;
        rows[addStart + k].wordMarks = newMarks;
      } else if (budget.fallbackPairsLeft > 0) {
        budget.fallbackPairsLeft -= 1;
        const [oldMarks, newMarks] = fallbackPrefixSuffixMarks(oldText, newText);
        rows[delStart + k].wordMarks = oldMarks;
        rows[addStart + k].wordMarks = newMarks;
      } else {
        return;
      }
    }
  }
}

// ---------------------------------------------------------------------------
// Unified diff parsing & per-side syntax highlighting (port of diff_model.rs)
// ---------------------------------------------------------------------------

function resolveCodeLang(langHint?: string, filePath?: string | null, sample?: string): Lang | null {
  if (filePath) {
    // Use basename for detectLang so spaces inside directories don't truncate the filename.
    const fileName = filePath.split(/[/\\]/).pop() ?? filePath;
    const lang = detectLang(fileName);
    if (lang && lang !== "diff") return lang;
  }
  const cleanedHint = langHint?.trim().toLowerCase();
  if (cleanedHint && cleanedHint !== "diff" && cleanedHint !== "patch") {
    const lang = detectLang(cleanedHint);
    if (lang && lang !== "diff") return lang;
  }
  if (sample) {
    const lang = detectLang(undefined, sample);
    if (lang && lang !== "diff") return lang;
  }
  return null;
}

function highlightHunkLines(rows: DiffRow[], langHint?: string, filePath?: string | null): void {
  const oldLines: string[] = [];
  const oldTargets: number[] = [];
  const newLines: string[] = [];
  const newTargets: number[] = [];

  rows.forEach((row, idx) => {
    if (row.kind === "context" || row.kind === "remove") {
      oldLines.push(row.text);
      oldTargets.push(idx);
    }
    if (row.kind === "context" || row.kind === "add") {
      newLines.push(row.text);
      newTargets.push(idx);
    }
  });

  const sample = newLines.length > 0 ? newLines.join("\n") : oldLines.join("\n");
  const lang = resolveCodeLang(langHint, filePath, sample);
  if (!lang) {
    for (const row of rows) {
      row.tokens = [{ kind: null, text: row.text }];
    }
    return;
  }

  const oldTokens = oldLines.length > 0 ? highlightCode(oldLines.join("\n"), lang) : [];
  const newTokens = newLines.length > 0 ? highlightCode(newLines.join("\n"), lang) : [];

  oldTargets.forEach((rowIdx, pos) => {
    if (rows[rowIdx].kind === "remove") {
      rows[rowIdx].tokens = oldTokens[pos] ?? [{ kind: null, text: rows[rowIdx].text }];
    }
  });
  newTargets.forEach((rowIdx, pos) => {
    rows[rowIdx].tokens = newTokens[pos] ?? [{ kind: null, text: rows[rowIdx].text }];
  });
}

/** Parses unified diff text (including multi-file patches) with line numbers, syntax tokens, and word-diff marks. */
export function parseUnifiedDiff(
  text: string,
  langHint?: string,
  explicitFilePath?: string,
): ParsedUnifiedDiff {
  const fallbackFilePath = extractExplicitPathToken(explicitFilePath);
  const rawHunks: DiffHunk[] = [];
  let current: DiffHunk | null = null;
  let pendingGit: string | null = null;
  let pendingMinus: string | null = null;
  let pendingPlus: string | null = null;
  let currentFilePath: string | null = fallbackFilePath;
  let oldLn = 1;
  let newLn = 1;
  let oldRemaining = 0;
  let newRemaining = 0;
  let hasOldNumbers = false;
  let hasNewNumbers = false;

  const isMetadataLine = (line: string): boolean =>
    line.startsWith("diff --git ") ||
    line.startsWith("--- ") ||
    line.startsWith("+++ ") ||
    line.startsWith("index ") ||
    line.startsWith("new file mode ") ||
    line.startsWith("deleted file mode ") ||
    line.startsWith("similarity index ") ||
    line.startsWith("rename from ") ||
    line.startsWith("rename to ");

  const flushCurrent = () => {
    if (current) {
      rawHunks.push(current);
      current = null;
    }
  };

  const normalized = text.replace(/\r\n/g, "\n");
  const lines = normalized.endsWith("\n") ? normalized.slice(0, -1).split("\n") : normalized.split("\n");
  for (const line of lines) {
    if (line.startsWith("diff --git ")) {
      flushCurrent();
      pendingGit = parseGitHeaderPath(line);
      pendingMinus = null;
      pendingPlus = null;
      currentFilePath = pendingGit ?? fallbackFilePath;
      continue;
    }

    const hunkDone = current !== null && oldRemaining === 0 && newRemaining === 0;
    if ((!current || hunkDone) && isMetadataLine(line)) {
      if (hunkDone) {
        flushCurrent();
        pendingGit = null;
        pendingMinus = null;
        pendingPlus = null;
      }
      if (line.startsWith("--- ")) {
        pendingMinus = cleanDiffPath(line.slice(4));
      } else if (line.startsWith("+++ ")) {
        pendingPlus = cleanDiffPath(line.slice(4));
      }
      currentFilePath = pendingPlus ?? pendingMinus ?? pendingGit ?? fallbackFilePath;
      continue;
    }

    const header = parseHunkHeader(line);
    if (header) {
      flushCurrent();
      currentFilePath = pendingPlus ?? pendingMinus ?? pendingGit ?? fallbackFilePath;
      current = {
        header: line,
        filePath: currentFilePath,
        oldStart: header.oldStart,
        newStart: header.newStart,
        rows: [],
      };
      oldLn = Math.max(1, header.oldStart);
      newLn = Math.max(1, header.newStart);
      oldRemaining = header.oldCount;
      newRemaining = header.newCount;
      continue;
    }

    if (!current) continue;
    if (line.startsWith("\\ ")) continue;

    if (line.startsWith("+")) {
      hasNewNumbers = true;
      current.rows.push({
        kind: "add",
        oldLine: null,
        newLine: newLn,
        text: line.slice(1),
        tokens: [],
        wordMarks: [],
      });
      newLn += 1;
      if (newRemaining > 0) newRemaining -= 1;
    } else if (line.startsWith("-")) {
      hasOldNumbers = true;
      current.rows.push({
        kind: "remove",
        oldLine: oldLn,
        newLine: null,
        text: line.slice(1),
        tokens: [],
        wordMarks: [],
      });
      oldLn += 1;
      if (oldRemaining > 0) oldRemaining -= 1;
    } else if (line.startsWith(" ")) {
      hasOldNumbers = true;
      hasNewNumbers = true;
      current.rows.push({
        kind: "context",
        oldLine: oldLn,
        newLine: newLn,
        text: line.slice(1),
        tokens: [],
        wordMarks: [],
      });
      oldLn += 1;
      newLn += 1;
      if (oldRemaining > 0) oldRemaining -= 1;
      if (newRemaining > 0) newRemaining -= 1;
    } else if (line === "" && (oldRemaining > 0 || newRemaining > 0)) {
      hasOldNumbers = true;
      hasNewNumbers = true;
      current.rows.push({
        kind: "context",
        oldLine: oldLn,
        newLine: newLn,
        text: "",
        tokens: [],
        wordMarks: [],
      });
      oldLn += 1;
      newLn += 1;
      if (oldRemaining > 0) oldRemaining -= 1;
      if (newRemaining > 0) newRemaining -= 1;
    }
  }

  flushCurrent();

  const budget: WordDiffBudget = {
    lcsPairsLeft: MAX_WORD_DIFF_PAIRS,
    fallbackPairsLeft: MAX_WORD_DIFF_FALLBACK_PAIRS,
    charsLeft: MAX_WORD_DIFF_CHARS,
  };
  for (const hunk of rawHunks) {
    annotateWordMarks(hunk.rows, budget);
    highlightHunkLines(hunk.rows, langHint, hunk.filePath ?? fallbackFilePath);
  }

  const filePath = rawHunks.find((h) => h.filePath)?.filePath ?? extractDiffFilePath(text, explicitFilePath);
  return { filePath, hunks: rawHunks, hasOldNumbers, hasNewNumbers };
}

function renderRowTokens(row: DiffRow, rowKey: string): ReactNode {
  if (!row.text) return " ";
  const wordCls =
    row.kind === "add" ? "diff-word-add" : row.kind === "remove" ? "diff-word-del" : "";
  const tokens = row.tokens.length > 0 ? row.tokens : [{ kind: null, text: row.text }];

  if (!wordCls || row.wordMarks.length === 0) {
    return tokens.map((tok, i) =>
      tok.kind ? (
        <span key={`${rowKey}-${i}`} className={`tok-${tok.kind}`}>
          {tok.text}
        </span>
      ) : (
        tok.text
      ),
    );
  }

  const out: ReactNode[] = [];
  let pos = 0;
  let markIdx = 0;
  let segKey = 0;

  for (const tok of tokens) {
    const tokStart = pos;
    const tokEnd = pos + tok.text.length;
    let cursor = tokStart;
    while (markIdx < row.wordMarks.length && row.wordMarks[markIdx].end <= cursor) {
      markIdx += 1;
    }

    let scan = markIdx;
    while (scan < row.wordMarks.length && row.wordMarks[scan].start < tokEnd) {
      const m = row.wordMarks[scan];
      if (m.start > cursor) {
        const plainSlice = tok.text.slice(cursor - tokStart, m.start - tokStart);
        out.push(
          tok.kind ? (
            <span key={`${rowKey}-${segKey++}`} className={`tok-${tok.kind}`}>
              {plainSlice}
            </span>
          ) : (
            plainSlice
          ),
        );
      }
      const hiStart = Math.max(cursor, m.start);
      const hiEnd = Math.min(tokEnd, m.end);
      const hiSlice = tok.text.slice(hiStart - tokStart, hiEnd - tokStart);
      const cls = tok.kind ? `tok-${tok.kind} ${wordCls}` : wordCls;
      out.push(
        <span key={`${rowKey}-${segKey++}`} className={cls}>
          {hiSlice}
        </span>,
      );
      cursor = hiEnd;
      if (m.end <= tokEnd) {
        scan += 1;
        markIdx = scan;
      } else {
        break;
      }
    }

    if (cursor < tokEnd) {
      const tailSlice = tok.text.slice(cursor - tokStart);
      out.push(
        tok.kind ? (
          <span key={`${rowKey}-${segKey++}`} className={`tok-${tok.kind}`}>
            {tailSlice}
          </span>
        ) : (
          tailSlice
        ),
      );
    }
    pos = tokEnd;
  }

  return out;
}

export function DiffView({
  text,
  langHint,
  filePath,
}: {
  text: string;
  langHint?: string;
  filePath?: string;
}) {
  const parsed = useMemo(
    () => parseUnifiedDiff(text, langHint, filePath),
    [text, langHint, filePath],
  );

  // Fallback for header-only or hunkless diff snippets.
  if (parsed.hunks.length === 0) {
    const normalizedFallback = text.replace(/\r\n/g, "\n");
    const rawLines = normalizedFallback.endsWith("\n")
      ? normalizedFallback.slice(0, -1).split("\n")
      : normalizedFallback.split("\n");
    const sample = rawLines
      .filter((l) => !l.startsWith("+++ ") && !l.startsWith("--- ") && !l.startsWith("diff --git "))
      .map((l) => (l.startsWith("+") || l.startsWith("-") || l.startsWith(" ") ? l.slice(1) : l))
      .join("\n");
    const lang = resolveCodeLang(langHint, parsed.filePath, sample);
    const highlighted = lang ? highlightCode(sample, lang) : null;
    let bodyIdx = 0;

    return (
      <div className="max-w-full overflow-x-auto bg-side font-mono text-[12px] leading-[21px] sm:text-[12.5px]">
        <div className="min-w-full w-max">
          {rawLines.map((line, idx) => {
            if (line.startsWith("+++ ") || line.startsWith("--- ") || line.startsWith("diff --git ")) {
              return (
                <div key={idx} className="px-3 text-[11px] font-medium text-dim whitespace-pre">
                  {line}
                </div>
              );
            }
            const isAdd = line.startsWith("+");
            const isDel = line.startsWith("-");
            const content = isAdd || isDel || line.startsWith(" ") ? line.slice(1) : line;
            const toks = highlighted ? highlighted[bodyIdx] : null;
            bodyIdx += 1;
            const bgCls = isAdd ? "diff-add" : isDel ? "diff-del" : "";
            const signCls = isAdd ? "text-add-fg" : isDel ? "text-del-fg" : "text-faint";
            const sign = isAdd ? "+" : isDel ? "-" : " ";
            return (
              <div key={idx} className={`flex h-[21px] items-center whitespace-pre ${bgCls}`}>
                <span className={`w-[18px] shrink-0 select-none text-center text-[11px] ${signCls}`}>
                  {sign}
                </span>
                <span className="px-3 text-fg whitespace-pre">
                  {toks
                    ? toks.map((t, ti) =>
                        t.kind ? (
                          <span key={ti} className={`tok-${t.kind}`}>
                            {t.text}
                          </span>
                        ) : (
                          t.text
                        ),
                      )
                    : content || " "}
                </span>
              </div>
            );
          })}
        </div>
      </div>
    );
  }

  const maxLineNum = parsed.hunks.reduce((max, h) => {
    for (const r of h.rows) {
      if (r.oldLine !== null && r.oldLine > max) max = r.oldLine;
      if (r.newLine !== null && r.newLine > max) max = r.newLine;
    }
    return max;
  }, 1);
  const digits = Math.max(2, String(maxLineNum).length);
  const lnColStyle = { width: `${digits + 1.1}ch` };

  const showBoth = parsed.hasOldNumbers && parsed.hasNewNumbers;
  const showOld = parsed.hasOldNumbers;
  const showNew = parsed.hasNewNumbers;

  const hasMultipleFiles =
    new Set(parsed.hunks.map((h) => h.filePath ?? "")).size > 1;

  return (
    <div className="max-w-full overflow-hidden bg-side font-mono text-[12px] leading-[21px] sm:text-[12.5px]">
      {!hasMultipleFiles && parsed.filePath && (
        <div className="truncate border-b border-line bg-surface px-3 py-1 text-[11px] font-medium text-dim">
          {parsed.filePath}
        </div>
      )}
      {parsed.hunks.map((hunk, hIdx) => {
        const prevFile = hIdx > 0 ? parsed.hunks[hIdx - 1].filePath : null;
        const showFileHeader =
          hasMultipleFiles && Boolean(hunk.filePath) && (hIdx === 0 || hunk.filePath !== prevFile);
        const headerBorderCls =
          showFileHeader || (hIdx === 0 && !hasMultipleFiles)
            ? "border-b border-line"
            : "border-y border-line";
        return (
        <div key={hIdx}>
          {showFileHeader && (
            <div
              className={`truncate bg-surface px-3 py-1 text-[11px] font-medium text-dim ${
                hIdx === 0 ? "border-b border-line" : "border-y border-line"
              }`}
            >
              {hunk.filePath}
            </div>
          )}
          <div className={`${headerBorderCls} bg-surface px-3 py-0.5 text-[11px] text-cyan`}>
            {hunk.header}
          </div>
          <div className="flex min-w-0">
            {/* Fixed line-number & sign gutter matching Desktop diff_render.rs */}
            <div className="shrink-0 select-none border-r border-line bg-surface text-[11px] text-faint tabular-nums">
              {hunk.rows.map((row, rIdx) => {
                const bgCls =
                  row.kind === "add" ? "diff-add" : row.kind === "remove" ? "diff-del" : "";
                const signCls =
                  row.kind === "add"
                    ? "text-add-fg"
                    : row.kind === "remove"
                      ? "text-del-fg"
                      : "text-faint";
                const sign = row.kind === "add" ? "+" : row.kind === "remove" ? "-" : " ";
                return (
                  <div
                    key={rIdx}
                    className={`flex h-[21px] items-center ${bgCls}`}
                  >
                    {showOld && (
                      <span
                        style={lnColStyle}
                        className="pr-1.5 pl-1 text-right"
                      >
                        {row.oldLine ?? ""}
                      </span>
                    )}
                    {showNew && (showBoth || !showOld) && (
                      <span
                        style={lnColStyle}
                        className="pr-1.5 pl-1 text-right"
                      >
                        {row.newLine ?? ""}
                      </span>
                    )}
                    <span className={`w-[18px] text-center ${signCls}`}>{sign}</span>
                  </div>
                );
              })}
            </div>

            {/* Horizontally scrollable code pane with full-row background wash */}
            <div className="min-w-0 flex-1 overflow-x-auto">
              <div className="min-w-full w-max">
                {hunk.rows.map((row, rIdx) => {
                  const bgCls =
                    row.kind === "add" ? "diff-add" : row.kind === "remove" ? "diff-del" : "";
                  return (
                    <div
                      key={rIdx}
                      className={`h-[21px] px-3 leading-[21px] text-fg whitespace-pre ${bgCls}`}
                    >
                      {renderRowTokens(row, `${hIdx}-${rIdx}`)}
                    </div>
                  );
                })}
              </div>
            </div>
          </div>
        </div>
        );
      })}
    </div>
  );
}
