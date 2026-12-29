import type { UsageTotals } from "./types";

/** Compact token formatting matching Desktop GUI (e.g. 0, 842, 5.4K, 200K, 1M). */
export function formatTokens(tokens: number): string {
  if (!Number.isFinite(tokens) || tokens <= 0) return "0";
  if (tokens < 1000) return String(Math.round(tokens));
  if (tokens < 10_000) {
    const v = tokens / 1000;
    return `${v.toFixed(1).replace(/\.0$/, "")}K`;
  }
  const roundedK = Math.round(tokens / 1000);
  if (roundedK < 1000) {
    return `${roundedK}K`;
  }
  const m = tokens / 1_000_000;
  return `${m >= 10 ? Math.round(m) : m.toFixed(1).replace(/\.0$/, "")}M`;
}

/** Dollar formatting for billed or estimated API cost. */
export function formatUsd(usd: number): string {
  if (!Number.isFinite(usd) || usd <= 0) return "$0.00";
  if (usd < 0.01) return `$${usd.toFixed(4)}`;
  return `$${usd.toFixed(2)}`;
}

export interface UsageDisplay {
  pct: number;
  contextLabel: string;
  cachePct: number | null;
  costLabel: string | null;
  costTone: "billed" | "estimated" | "unpriced" | "none";
}

function finitePositive(n: number | undefined): number {
  return typeof n === "number" && Number.isFinite(n) && n > 0 ? n : 0;
}

/** Derives display strings for topbar meter, context popover, and Activity Context card. */
export function describeUsage(usage: UsageTotals): UsageDisplay {
  const win = finitePositive(usage.context_window);
  const ctxTokens = finitePositive(usage.context_tokens);
  const pct = win > 0 ? Math.min(100, Math.max(0, (ctxTokens / win) * 100)) : 0;
  const contextLabel =
    win > 0 ? `${formatTokens(ctxTokens)} / ${formatTokens(win)}` : formatTokens(ctxTokens);

  // Per Protocol 39, `usage.input` already includes cached tokens.
  const input = finitePositive(usage.input);
  const cacheRead = finitePositive(usage.cache_read);
  const cacheBase = Math.max(input, cacheRead);
  const cachePct = cacheBase > 0 ? Math.min(100, Math.round((cacheRead / cacheBase) * 100)) : null;

  const billed = finitePositive(usage.cost_usd);
  const est = finitePositive(usage.estimated_api_cost_usd);
  const hasUnpriced = finitePositive(usage.unpriced_requests) > 0;
  const hasFiniteBilled =
    typeof usage.cost_usd === "number" && Number.isFinite(usage.cost_usd);
  const hasExplicitZeroBilled = hasFiniteBilled && usage.cost_usd === 0;

  let costLabel: string | null = null;
  let costTone: UsageDisplay["costTone"] = "none";
  if (billed > 0 && est > 0) {
    const sum = formatUsd(billed + est);
    costLabel = hasUnpriced ? `? + ~${sum} API` : `~${sum} API`;
    costTone = "estimated";
  } else if (billed > 0) {
    const b = formatUsd(billed);
    costLabel = hasUnpriced ? `? + ${b}` : b;
    costTone = "billed";
  } else if (est > 0) {
    const e = formatUsd(est);
    costLabel = hasUnpriced ? `? + ~${e} API` : `~${e} API`;
    costTone = "estimated";
  } else if (hasUnpriced || (usage.turns > 0 && !hasFiniteBilled)) {
    costLabel = "unpriced";
    costTone = "unpriced";
  } else if (hasExplicitZeroBilled) {
    costLabel = "$0.00";
    costTone = "billed";
  }

  return { pct, contextLabel, cachePct, costLabel, costTone };
}

/** Relative short age matching Desktop sidebar rows: now, 25s, 3m, 2h, 4d. Returns "" for missing timestamps. */
export function formatRelativeAge(tsMs: number, nowMs = Date.now()): string {
  if (!Number.isFinite(tsMs) || tsMs <= 0) return "";
  const diffSec = Math.max(0, Math.floor((nowMs - tsMs) / 1000));
  if (diffSec < 10) return "now";
  if (diffSec < 60) return `${diffSec}s`;
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) return `${mins}m`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `${hours}h`;
  const days = Math.floor(hours / 24);
  if (days < 30) return `${days}d`;
  const months = Math.floor(days / 30);
  if (months < 12) return `${months}mo`;
  return `${Math.floor(months / 12)}y`;
}

/** Extracts final folder name from POSIX or Windows cwd paths. */
export function cwdBasename(cwd: string): string {
  const trimmed = cwd.replace(/[\\/]+$/, "");
  if (!trimmed) return cwd || "/";
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || trimmed;
}
