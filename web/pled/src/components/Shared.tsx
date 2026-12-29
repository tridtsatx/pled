import type { ReactNode } from "react";
import { Check, Copy, GithubLogo, Star, User, WindowsLogoIcon } from "@phosphor-icons/react";
import { siApple, siLinux } from "simple-icons";
import { PledMark } from "./PledMark";

export const SITE_HOST: string = import.meta.env.VITE_SITE_HOST || "pled.sh";
export const INSTALL = `curl -fsSL https://${SITE_HOST} | sh`;
export const INSTALL_WINDOWS = `irm https://${SITE_HOST} | iex`;

/** A section block. (The page is prerendered to HTML: nothing waits for JS to appear.) */
export function Reveal({ children, className }: { children: ReactNode; delay?: number; className?: string }) {
  return <div className={className}>{children}</div>;
}

/** A command with a copy button; `client.ts` wires the click and the short "Copied" state. */
export function CopyCommand({
  command,
  windows,
  className = "",
}: {
  command: string;
  /** What Windows visitors get instead; `client.ts` swaps it in (the prerendered HTML keeps `command`). */
  windows?: string;
  className?: string;
}) {
  return (
    <div
      data-windows-command={windows}
      className={`flex h-11 items-stretch rounded-[2px] border border-line bg-side ${className}`}
    >
      <pre className="flex min-w-0 flex-1 items-center overflow-x-auto px-4 font-mono text-[12px] text-strong">
        <code>{command}</code>
      </pre>
      <button
        type="button"
        data-copy={command}
        aria-label="Copy the command"
        title="Copy"
        className="copy-btn tap flex w-11 shrink-0 items-center justify-center border-l border-line text-dim hover:text-strong"
      >
        <Copy size={16} className="icon-copy" />
        <Check size={16} weight="bold" className="icon-check text-accent" />
        <span className="sr-only" aria-live="polite" />
      </button>
    </div>
  );
}

/** A brand mark from Simple Icons, in a square chip. Not interactive, so no hover. */
export function PlatformChip({ icon, name }: { icon: { path: string }; name: string }) {
  return (
    <span
      role="img"
      aria-label={name}
      title={name}
      className="flex h-8 w-8 items-center justify-center rounded-[2px] border border-line2 text-fg"
    >
      <svg viewBox="0 0 24 24" width="15" height="15" fill="currentColor" aria-hidden="true">
        <path d={icon.path} />
      </svg>
    </span>
  );
}

/** A small release-stage tag: "preview" (works, not finished) or "beta" (close to done). */
export function StageTag({ stage }: { stage: "preview" | "beta" }) {
  return (
    <span className="rounded-[2px] border border-line2 px-1.5 py-px font-mono text-[10px] leading-4 text-dim">
      {stage}
    </span>
  );
}

/** Platform chips. `preview` tags Linux and macOS as a preview; Windows always carries "beta". */
export function Platforms({ mac, windows = false, preview = false }: { mac: boolean; windows?: boolean; preview?: boolean }) {
  return (
    <span className="flex items-center gap-2">
      <PlatformChip icon={siLinux} name={preview ? "Linux, preview" : "Linux"} />
      {mac && <PlatformChip icon={siApple} name={preview ? "macOS, preview" : "macOS"} />}
      {preview && <StageTag stage="preview" />}
      {windows && (
        <>
          <span
            role="img"
            aria-label="Windows, beta"
            title="Windows, beta"
            className="ml-1 flex h-8 w-8 items-center justify-center rounded-[2px] border border-line2 text-fg"
          >
            <WindowsLogoIcon size={15} weight="fill" aria-hidden="true" />
          </span>
          <StageTag stage="beta" />
        </>
      )}
    </span>
  );
}

export function Wordmark() {
  return (
    <a href="/" className="flex items-center gap-px font-mono text-[19px] font-semibold text-strong no-underline" aria-label="Pled">
      <PledMark size={24} radius={3} />
      <span className="leading-none">led</span>
    </a>
  );
}

export function Header() {
  return (
    <header className="sticky top-0 z-20 border-b border-line bg-side/90 backdrop-blur-md">
      <div className="relative mx-auto flex h-16 max-w-6xl items-center gap-4 px-5 sm:gap-8">
        <Wordmark />
        <nav className="ml-auto flex items-center gap-4 text-sm text-dim sm:gap-6" aria-label="Sections">
          <a className="link whitespace-nowrap" href="/rc">Remote Control</a>
          <a className="link hidden whitespace-nowrap sm:inline" href="/telemetry">Telemetry</a>
          <a
            className="link inline-flex items-center gap-1.5 whitespace-nowrap no-underline"
            href="https://github.com/tridtsatx/pled"
            aria-label="Pled Harness source on GitHub"
          >
            <GithubLogo size={20} className="shrink-0" aria-hidden="true" />
            {/* Shown by client.ts once /v1/github answers with stars > 0; stays hidden without JS. */}
            <span data-gh-stars hidden className="hidden items-center gap-1 font-mono text-xs whitespace-nowrap tabular-nums">
              <Star size={12} weight="fill" aria-hidden="true" />
              <span data-gh-stars-text />
            </span>
          </a>
          {/* Shown by client.ts once /v1/alive answers with a count; stays hidden without JS. */}
          <span data-alive hidden className="hidden items-center gap-1.5 font-mono text-xs whitespace-nowrap md:inline-flex">
            <User size={16} aria-hidden="true" />
            <span data-alive-text />
          </span>
        </nav>
      </div>
    </header>
  );
}

export function Footer() {
  return (
    <footer className="border-t border-line bg-side">
      <div className="mx-auto flex max-w-6xl flex-wrap items-center gap-x-8 gap-y-4 px-5 py-10 text-sm text-dim">
        <Wordmark />
        <a className="link" href="/rc">Remote Control</a>
        <a className="link" href="/telemetry">Telemetry</a>
        <a className="link" href="/windows">Windows and WSL2</a>
        <a className="link" href="/relay">Run your own relay</a>
        <a className="link" href="https://github.com/tridtsatx/pled">Harness source</a>
        <a className="link" href="https://github.com/tridtsatx/pled-ide">IDE source</a>
        <a className="link" href="https://github.com/tridtsatx/pgpui">pgpui</a>
        <span className="ml-auto">Open source, AGPL-3.0-or-later. No cookies, no tracking.</span>
      </div>
    </footer>
  );
}

