import { useMemo, type ReactNode } from "react";
import { CheckIcon, CopyIcon } from "./PledIcons";
import { sanitizeHref } from "../security/url";
import { highlightCode, type HighlightToken } from "../syntax/highlight";
import { useCopyFeedback } from "./CopyControls";

export type InlineNode =
  | { type: "text"; value: string }
  | { type: "strong"; children: InlineNode[] }
  | { type: "em"; children: InlineNode[] }
  | { type: "del"; children: InlineNode[] }
  | { type: "code"; value: string }
  | { type: "link"; href: string; children: InlineNode[] }
  | { type: "break" };

export type BlockNode =
  | { type: "heading"; depth: 1 | 2 | 3 | 4 | 5 | 6; children: InlineNode[] }
  | { type: "paragraph"; children: InlineNode[] }
  | { type: "code"; lang: string; value: string }
  | { type: "blockquote"; children: BlockNode[] }
  | { type: "list"; ordered: boolean; start: number; items: BlockNode[][] }
  | { type: "table"; headers: InlineNode[][]; rows: InlineNode[][][] }
  | { type: "hr" };

/**
 * Pure AST inline parser. Raw HTML is intentionally kept as literal text nodes
 * so React escapes it and XSS is impossible by construction.
 */
export function parseInline(input: string, depth = 0): InlineNode[] {
  if (depth > 16 || !input) {
    return input ? [{ type: "text", value: input }] : [];
  }
  const nodes: InlineNode[] = [];
  let i = 0;
  let plain = "";

  const flushPlain = () => {
    if (plain) {
      nodes.push({ type: "text", value: plain });
      plain = "";
    }
  };

  while (i < input.length) {
    const ch = input[i];

    // Escaped ASCII punctuation
    if (ch === "\\" && i + 1 < input.length && /[\\`*_{}[\]()#+\-.!~|]/.test(input[i + 1])) {
      plain += input[i + 1];
      i += 2;
      continue;
    }

    // Hard line break
    if (ch === "\n") {
      flushPlain();
      nodes.push({ type: "break" });
      i += 1;
      continue;
    }

    // Inline code span (supports multi-backtick fences)
    if (ch === "`") {
      let tickLen = 1;
      while (input[i + tickLen] === "`") tickLen += 1;
      const fence = input.slice(i, i + tickLen);
      const closeIdx = input.indexOf(fence, i + tickLen);
      if (closeIdx !== -1) {
        let code = input.slice(i + tickLen, closeIdx);
        if (code.length >= 2 && code.startsWith(" ") && code.endsWith(" ") && code.trim().length > 0) {
          code = code.slice(1, -1);
        }
        flushPlain();
        nodes.push({ type: "code", value: code });
        i = closeIdx + tickLen;
        continue;
      }
      plain += fence;
      i += tickLen;
      continue;
    }

    // Markdown link [label](url)
    if (ch === "[") {
      const closeBracket = findClosingBracket(input, i);
      if (closeBracket !== -1 && input[closeBracket + 1] === "(") {
        const closeParen = findClosingParen(input, closeBracket + 1);
        if (closeParen !== -1) {
          const label = input.slice(i + 1, closeBracket);
          const rawUrl = input.slice(closeBracket + 2, closeParen).trim();
          const urlToken = rawUrl.split(/\s+/)[0] ?? "";
          const unwrapped =
            urlToken.startsWith("<") && urlToken.endsWith(">")
              ? urlToken.slice(1, -1)
              : urlToken;
          const safeHref = sanitizeHref(unwrapped);
          flushPlain();
          if (safeHref) {
            nodes.push({
              type: "link",
              href: safeHref,
              children: parseInline(label, depth + 1),
            });
          } else {
            // Rejected unsafe scheme (e.g. javascript:, data:): keep label as inert text.
            nodes.push(...parseInline(label, depth + 1));
          }
          i = closeParen + 1;
          continue;
        }
      }
    }

    // Strikethrough ~~text~~
    if (ch === "~" && input[i + 1] === "~") {
      const closeIdx = input.indexOf("~~", i + 2);
      if (closeIdx !== -1 && closeIdx > i + 2) {
        flushPlain();
        nodes.push({ type: "del", children: parseInline(input.slice(i + 2, closeIdx), depth + 1) });
        i = closeIdx + 2;
        continue;
      }
    }

    // Bold **text** or __text__
    if ((ch === "*" && input[i + 1] === "*") || (ch === "_" && input[i + 1] === "_")) {
      const closeIdx = findClosingDoubleMarker(input, i + 2, ch);
      if (closeIdx !== -1 && closeIdx > i + 2) {
        flushPlain();
        nodes.push({
          type: "strong",
          children: parseInline(input.slice(i + 2, closeIdx), depth + 1),
        });
        i = closeIdx + 2;
        continue;
      }
    }

    // Italic *text* or _text_
    if (ch === "*" || ch === "_") {
      const prev = i > 0 ? input[i - 1] : " ";
      const next = i + 1 < input.length ? input[i + 1] : " ";
      const canOpen =
        next !== " " && next !== "\n" && (ch === "*" || !/[A-Za-z0-9]/.test(prev));
      if (canOpen) {
        const closeIdx = findClosingSingleMarker(input, i + 1, ch);
        if (closeIdx !== -1 && closeIdx > i + 1) {
          flushPlain();
          nodes.push({
            type: "em",
            children: parseInline(input.slice(i + 1, closeIdx), depth + 1),
          });
          i = closeIdx + 1;
          continue;
        }
      }
    }

    // Bare autolink for explicit https:// or http:// URLs
    if (
      (ch === "h" && (input.startsWith("https://", i) || input.startsWith("http://", i))) &&
      (i === 0 || /[\s(]/.test(input[i - 1]))
    ) {
      const match = input.slice(i).match(/^https?:\/\/[^\s<>"')\]]+/);
      if (match) {
        const candidate = match[0].replace(/[.,;:!?]+$/, "");
        const safeHref = sanitizeHref(candidate);
        if (safeHref) {
          flushPlain();
          nodes.push({
            type: "link",
            href: safeHref,
            children: [{ type: "text", value: candidate }],
          });
          i += candidate.length;
          continue;
        }
      }
    }

    plain += ch;
    i += 1;
  }

  flushPlain();
  return nodes;
}

function findClosingBracket(input: string, openIdx: number): number {
  let depth = 0;
  for (let i = openIdx; i < input.length; i++) {
    if (input[i] === "\\") {
      i += 1;
      continue;
    }
    if (input[i] === "[") depth += 1;
    else if (input[i] === "]") {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function findClosingParen(input: string, openIdx: number): number {
  let depth = 0;
  for (let i = openIdx; i < input.length; i++) {
    if (input[i] === "\\") {
      i += 1;
      continue;
    }
    if (input[i] === "(") depth += 1;
    else if (input[i] === ")") {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function findClosingDoubleMarker(input: string, start: number, ch: string): number {
  let singleOpen = false;
  for (let i = start; i < input.length; i++) {
    if (input[i] === "\\") {
      i += 1;
      continue;
    }
    if (input[i] === "`") {
      const close = input.indexOf("`", i + 1);
      if (close !== -1) {
        i = close;
        continue;
      }
    }
    if (input[i] === ch) {
      let run = 1;
      while (input[i + run] === ch) run += 1;
      if (run === 1) {
        singleOpen = !singleOpen;
      } else if (run === 2 && input[i - 1] !== " " && input[i - 1] !== "\n") {
        return i;
      } else if (run >= 3 && input[i - 1] !== " " && input[i - 1] !== "\n") {
        // For `**bold *and italic***`, close the inner single marker first so `**` lands at the end.
        return singleOpen ? i + (run - 2) : i;
      }
      i += run - 1;
    }
  }
  return -1;
}

function findClosingSingleMarker(input: string, start: number, marker: string): number {
  for (let i = start; i < input.length; i++) {
    if (input[i] === "\\") {
      i += 1;
      continue;
    }
    if (input[i] === "`") {
      const close = input.indexOf("`", i + 1);
      if (close !== -1) {
        i = close;
        continue;
      }
    }
    if (input[i] === marker && input[i - 1] !== " " && input[i - 1] !== "\n") {
      if (input[i + 1] === marker) {
        i += 1;
        continue;
      }
      if (marker === "_" && i + 1 < input.length && /[A-Za-z0-9]/.test(input[i + 1])) {
        continue;
      }
      return i;
    }
  }
  return -1;
}

function splitTableRow(line: string): string[] {
  let trimmed = line.trim();
  if (trimmed.startsWith("|")) trimmed = trimmed.slice(1);
  if (trimmed.endsWith("|")) trimmed = trimmed.slice(0, -1);
  const cells: string[] = [];
  let cur = "";
  for (let i = 0; i < trimmed.length; i++) {
    if (trimmed[i] === "\\" && trimmed[i + 1] === "|") {
      cur += "|";
      i += 1;
    } else if (trimmed[i] === "|") {
      cells.push(cur.trim());
      cur = "";
    } else {
      cur += trimmed[i];
    }
  }
  cells.push(cur.trim());
  return cells;
}

function isTableSeparator(line: string): boolean {
  const trimmed = line.trim();
  if (!trimmed.includes("-")) return false;
  const cells = splitTableRow(trimmed);
  return cells.length > 0 && cells.every((c) => /^:?-{3,}:?$/.test(c));
}

function isBlockStart(lines: string[], idx: number): boolean {
  const line = lines[idx];
  if (/^\s*```|^\s*~~~/.test(line)) return true;
  if (/^#{1,6}\s+/.test(line)) return true;
  if (/^\s*([-*_])\1{2,}\s*$/.test(line)) return true;
  if (/^\s*>\s?/.test(line)) return true;
  if (/^\s*[-*+]\s+/.test(line)) return true;
  if (/^\s*\d+[.)]\s+/.test(line)) return true;
  if (idx + 1 < lines.length && line.includes("|") && isTableSeparator(lines[idx + 1])) {
    return true;
  }
  return false;
}

/**
 * Pure AST block parser covering headings, paragraphs, fenced code blocks,
 * blockquotes, ordered/unordered/nested lists, GFM tables, and horizontal rules.
 */
export function parseBlocks(source: string, depth = 0): BlockNode[] {
  if (depth > 8) {
    return [{ type: "paragraph", children: parseInline(source) }];
  }
  const lines = source.replace(/\r\n?/g, "\n").split("\n");
  const blocks: BlockNode[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];

    // Blank line
    if (!line.trim()) {
      i += 1;
      continue;
    }

    // Fenced code block
    const fenceMatch = line.match(/^\s*(`{3,}|~{3,})\s*([^\s`~]*)/);
    if (fenceMatch) {
      const marker = fenceMatch[1];
      const lang = fenceMatch[2] ?? "";
      const fenceChar = marker[0];
      const closeRe = new RegExp(`^\\s*${fenceChar}{${marker.length},}\\s*$`);
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length && !closeRe.test(lines[i])) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      blocks.push({ type: "code", lang, value: codeLines.join("\n") });
      continue;
    }

    // ATX heading
    const headingMatch = line.match(/^(#{1,6})\s+(.+?)\s*#*\s*$/);
    if (headingMatch) {
      const headingDepth = headingMatch[1].length as 1 | 2 | 3 | 4 | 5 | 6;
      blocks.push({ type: "heading", depth: headingDepth, children: parseInline(headingMatch[2]) });
      i += 1;
      continue;
    }

    // Horizontal rule
    if (/^\s*([-*_])(?:\s*\1){2,}\s*$/.test(line)) {
      blocks.push({ type: "hr" });
      i += 1;
      continue;
    }

    // GFM table
    if (i + 1 < lines.length && line.includes("|") && isTableSeparator(lines[i + 1])) {
      const headerCells = splitTableRow(line).map((c) => parseInline(c));
      i += 2;
      const rows: InlineNode[][][] = [];
      while (i < lines.length && lines[i].trim() && lines[i].includes("|")) {
        rows.push(splitTableRow(lines[i]).map((c) => parseInline(c)));
        i += 1;
      }
      blocks.push({ type: "table", headers: headerCells, rows });
      continue;
    }

    // Blockquote
    if (/^\s*>\s?/.test(line)) {
      const quoteLines: string[] = [];
      while (i < lines.length && /^\s*>\s?/.test(lines[i])) {
        quoteLines.push(lines[i].replace(/^\s*>\s?/, ""));
        i += 1;
      }
      blocks.push({ type: "blockquote", children: parseBlocks(quoteLines.join("\n"), depth + 1) });
      continue;
    }

    // Ordered or unordered list (supports nested indentation)
    const ulMatch = line.match(/^(\s*)[-*+]\s+(.*)$/);
    const olMatch = line.match(/^(\s*)(\d+)[.)]\s+(.*)$/);
    if (ulMatch || olMatch) {
      const ordered = Boolean(olMatch);
      const baseIndent = (ulMatch ? ulMatch[1] : olMatch![1]).length;
      const start = olMatch ? Number(olMatch[2]) : 1;
      const items: BlockNode[][] = [];

      while (i < lines.length) {
        const cur = lines[i];
        if (!cur.trim()) {
          // Peek ahead: keep list going if next non-empty line is another item at same indent
          let j = i + 1;
          while (j < lines.length && !lines[j].trim()) j += 1;
          if (j >= lines.length) break;
          const nextRe = ordered ? /^(\s*)\d+[.)]\s+/ : /^(\s*)[-*+]\s+/;
          const nextMatch = lines[j].match(nextRe);
          if (nextMatch && nextMatch[1].length >= baseIndent) {
            i = j;
            continue;
          }
          break;
        }
        const itemRe = ordered ? /^(\s*)\d+[.)]\s+(.*)$/ : /^(\s*)[-*+]\s+(.*)$/;
        const itemMatch = cur.match(itemRe);
        if (!itemMatch || itemMatch[1].length !== baseIndent) {
          break;
        }
        const itemLines: string[] = [itemMatch[2]];
        i += 1;
        while (i < lines.length) {
          const cont = lines[i];
          if (!cont.trim()) {
            let j = i + 1;
            while (j < lines.length && !lines[j].trim()) j += 1;
            if (j < lines.length && lines[j].match(/^\s*/)?.[0].length! > baseIndent) {
              itemLines.push("");
              i += 1;
              continue;
            }
            break;
          }
          const contIndent = cont.match(/^(\s*)/)?.[1].length ?? 0;
          if (contIndent > baseIndent) {
            const strip = Math.min(contIndent, baseIndent + 2);
            itemLines.push(cont.slice(strip));
            i += 1;
            continue;
          }
          if (isBlockStart(lines, i)) break;
          itemLines.push(cont.trim());
          i += 1;
        }
        items.push(parseBlocks(itemLines.join("\n"), depth + 1));
      }
      blocks.push({ type: "list", ordered, start, items });
      continue;
    }

    // Paragraph
    const paraLines: string[] = [line];
    i += 1;
    while (i < lines.length && lines[i].trim() && !isBlockStart(lines, i)) {
      paraLines.push(lines[i]);
      i += 1;
    }
    blocks.push({ type: "paragraph", children: parseInline(paraLines.join("\n")) });
  }

  return blocks;
}

export function HighlightedCode({ value, lang }: { value: string; lang?: string }) {
  const lines = useMemo(() => highlightCode(value, lang), [value, lang]);
  return (
    <>
      {lines.map((tokens: HighlightToken[], lineIdx: number) => (
        <span key={lineIdx}>
          {tokens.map((tok, tokIdx) =>
            tok.kind ? (
              <span key={tokIdx} className={`tok-${tok.kind}`}>
                {tok.text}
              </span>
            ) : (
              tok.text
            ),
          )}
          {lineIdx < lines.length - 1 ? "\n" : null}
        </span>
      ))}
    </>
  );
}

function CodeBlock({ lang, value }: { lang: string; value: string }) {
  const { copied, copy } = useCopyFeedback(1600);

  return (
    <div className="my-2.5 max-w-full overflow-hidden rounded-md border border-line bg-side">
      <div className="flex h-8 items-center justify-between gap-2 border-b border-line px-3 font-mono text-[11px] text-dim">
        <span className="min-w-0 truncate">{lang || "text"}</span>
        <button
          type="button"
          onClick={() => copy(value)}
          className="tap inline-flex h-6 shrink-0 items-center gap-1 rounded-sm border border-line2 bg-surface px-2 text-[11px] text-fg hover:border-faint hover:bg-hover hover:text-strong"
          aria-label="Copy code block"
        >
          {copied ? <CheckIcon size={12} className="text-ok" /> : <CopyIcon size={12} />}
          <span>{copied ? "Copied" : "Copy"}</span>
        </button>
      </div>
      <pre className="transcript-code code-pre m-0 max-w-full overflow-x-auto p-3 font-mono text-fg">
        <code>
          <HighlightedCode value={value} lang={lang} />
        </code>
      </pre>
    </div>
  );
}

function renderInline(nodes: InlineNode[], keyPrefix: string): ReactNode[] {
  return nodes.map((node, idx) => {
    const key = `${keyPrefix}-${idx}`;
    switch (node.type) {
      case "text":
        return node.value;
      case "break":
        return <br key={key} />;
      case "code":
        return (
          <code
            key={key}
            className="rounded-sm bg-surface px-1 py-0.5 font-mono text-[0.88em] [overflow-wrap:anywhere] text-strong"
          >
            {node.value}
          </code>
        );
      case "strong":
        return (
          <strong key={key} className="font-semibold text-strong">
            {renderInline(node.children, key)}
          </strong>
        );
      case "em":
        return (
          <em key={key} className="italic">
            {renderInline(node.children, key)}
          </em>
        );
      case "del":
        return (
          <del key={key} className="line-through text-dim">
            {renderInline(node.children, key)}
          </del>
        );
      case "link":
        return (
          <a
            key={key}
            href={node.href}
            target="_blank"
            rel="noopener noreferrer nofollow"
            className="text-accent-text [overflow-wrap:anywhere] underline decoration-accent-line underline-offset-2 hover:text-strong"
          >
            {renderInline(node.children, key)}
          </a>
        );
    }
  });
}

function renderBlocks(blocks: BlockNode[], keyPrefix: string): ReactNode[] {
  return blocks.map((block, idx) => {
    const key = `${keyPrefix}-${idx}`;
    switch (block.type) {
      case "heading": {
        const cls =
          block.depth === 1
            ? "mt-4 mb-2 text-[1.28em] font-semibold break-words text-strong"
            : block.depth === 2
              ? "mt-3.5 mb-1.5 text-[1.14em] font-semibold break-words text-strong"
              : "mt-3 mb-1 text-[1em] font-semibold break-words text-strong";
        if (block.depth === 1) return <h1 key={key} className={cls}>{renderInline(block.children, key)}</h1>;
        if (block.depth === 2) return <h2 key={key} className={cls}>{renderInline(block.children, key)}</h2>;
        if (block.depth === 3) return <h3 key={key} className={cls}>{renderInline(block.children, key)}</h3>;
        if (block.depth === 4) return <h4 key={key} className={cls}>{renderInline(block.children, key)}</h4>;
        if (block.depth === 5) return <h5 key={key} className={cls}>{renderInline(block.children, key)}</h5>;
        return <h6 key={key} className={cls}>{renderInline(block.children, key)}</h6>;
      }
      case "paragraph":
        return (
          <p key={key} className="my-2 leading-relaxed whitespace-pre-wrap [overflow-wrap:anywhere]">
            {renderInline(block.children, key)}
          </p>
        );
      case "code":
        return <CodeBlock key={key} lang={block.lang} value={block.value} />;
      case "hr":
        return <hr key={key} className="my-3 border-line" />;
      case "blockquote":
        return (
          <blockquote
            key={key}
            className="my-2 min-w-0 border-l-2 border-line2 pl-3 break-words text-dim"
          >
            {renderBlocks(block.children, key)}
          </blockquote>
        );
      case "list": {
        const ListTag = block.ordered ? "ol" : "ul";
        return (
          <ListTag
            key={key}
            start={block.ordered && block.start !== 1 ? block.start : undefined}
            className={`my-2 space-y-1 pl-5 ${block.ordered ? "list-decimal" : "list-disc"}`}
          >
            {block.items.map((itemBlocks, itemIdx) => (
              <li key={`${key}-li-${itemIdx}`} className="min-w-0 leading-relaxed break-words">
                {renderBlocks(itemBlocks, `${key}-li-${itemIdx}`)}
              </li>
            ))}
          </ListTag>
        );
      }
      case "table":
        return (
          <div key={key} className="my-3 max-w-full overflow-x-auto">
            <table className="w-full border-collapse text-left text-[0.93em]">
              <thead className="text-strong">
                <tr>
                  {block.headers.map((cell, ci) => (
                    <th
                      key={`${key}-th-${ci}`}
                      className="border-b border-line2 py-1.5 pr-4 pl-0 font-semibold whitespace-nowrap last:pr-0"
                    >
                      {renderInline(cell, `${key}-th-${ci}`)}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {block.rows.map((row, ri) => (
                  <tr key={`${key}-tr-${ri}`} className="border-b border-line">
                    {row.map((cell, ci) => (
                      <td
                        key={`${key}-td-${ri}-${ci}`}
                        className="py-1.5 pr-4 pl-0 align-top last:pr-0"
                      >
                        {renderInline(cell, `${key}-td-${ri}-${ci}`)}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        );
    }
  });
}

export function Markdown({ content }: { content: string }) {
  const blocks = parseBlocks(content);
  return <div className="transcript-body max-w-full min-w-0 text-fg [&>*:first-child]:mt-0 [&>*:last-child]:mb-0">{renderBlocks(blocks, "md")}</div>;
}
