import type { ReactNode } from "react";
import { AppleLogo, DownloadSimple, WindowsLogoIcon } from "@phosphor-icons/react";
import { CopyCommand, INSTALL, INSTALL_WINDOWS } from "./Shared";

const UPDATE = `${INSTALL} -s -- update`;

/** What `client.ts` can offer as a download: `/download/latest/<kind>` redirects to the newest file. */
function DownloadButton({ kind, icon, label }: { kind: string; icon: ReactNode; label: string }) {
  return (
    <a
      href={`/download/latest/${kind}`}
      className="tap inline-flex h-11 w-full items-center justify-center gap-2.5 rounded-[2px] bg-cta px-5 text-sm font-semibold whitespace-nowrap text-accent-ink no-underline"
    >
      {icon}
      {label}
      <DownloadSimple size={16} weight="bold" aria-hidden="true" />
    </a>
  );
}

/** One OS layout: a primary action (44 px), a short caption, and an optional secondary block. */
function Variant({
  os,
  primary,
  caption,
  extra,
}: {
  os: "linux" | "windows" | "macos";
  primary: ReactNode;
  caption: ReactNode;
  extra?: ReactNode;
}) {
  return (
    <div data-variant={os}>
      {primary}
      <p className="mt-2.5 text-[13px] leading-relaxed text-dim">{caption}</p>
      {extra}
    </div>
  );
}

/**
 * A small download link for one installer, shown to every visitor under the install box.
 * `client.ts` marks the platform `data-missing` when the relay's listing lacks the file, and CSS
 * then swaps the link for a "soon" note, so nobody is sent to a 404.
 */
function PlatformLink({ kind, icon, label }: { kind: string; icon: ReactNode; label: string }) {
  return (
    <span data-platform={kind}>
      <a
        href={`/download/latest/${kind}`}
        className="tap inline-flex h-9 items-center gap-2 rounded-[2px] border border-line px-3.5 text-[13px] whitespace-nowrap text-fg no-underline"
      >
        {icon}
        {label}
        <DownloadSimple size={14} weight="bold" aria-hidden="true" />
      </a>
      <span data-soon className="inline-flex h-9 items-center gap-2 px-1 text-[13px] whitespace-nowrap text-dim">
        {icon}
        {label}: soon
      </span>
    </span>
  );
}

function Terminal({ label, command }: { label: string; command: string }) {
  return (
    <div className="mt-4">
      <div className="mb-2 text-[13px] text-strong">{label}</div>
      <CopyCommand command={command} />
    </div>
  );
}

/**
 * The install action. The three layouts sit in one grid cell, so the box is as tall as the tallest
 * and nothing moves when `client.ts` picks one (`data-os` on this element, set only after the
 * listing says the file exists). The prerendered HTML and Linux visitors see the terminal command.
 */
export function GetHarness({ compact = false, className = "" }: { compact?: boolean; className?: string }) {
  return (
    <div data-get className={className}>
      <Variant
        os="linux"
        primary={<CopyCommand command={INSTALL} windows={INSTALL_WINDOWS} />}
        caption="Linux and macOS. Picks the build for your CPU and libc, never asks for sudo. Linux musl is the headless server build."
        extra={!compact && <Terminal label="Update later" command={UPDATE} />}
      />
      <Variant
        os="windows"
        primary={<DownloadButton kind="windows-setup" icon={<WindowsLogoIcon size={18} weight="fill" aria-hidden="true" />} label="Download for Windows" />}
        caption={
          <>
            Windows 10 and 11, 64-bit, no admin. The installer is not signed yet, so Windows shows a warning:{" "}
            <a className="link" href="/harness#first-run">what to click</a>.
          </>
        }
        extra={!compact && <Terminal label="For terminal users" command={INSTALL_WINDOWS} />}
      />
      <Variant
        os="macos"
        primary={<DownloadButton kind="macos" icon={<AppleLogo size={18} weight="fill" aria-hidden="true" />} label="Download for macOS" />}
        caption={
          <>
            Apple Silicon only (M1 or newer), not Intel. The app is not notarized yet, so macOS asks once:{" "}
            <a className="link" href="/harness#first-run">what to click</a>.
          </>
        }
        extra={!compact && <Terminal label="For terminal users" command={INSTALL} />}
      />
      <div data-platforms className="mt-4 flex flex-wrap items-center gap-2">
        <span className="mr-1 text-[13px] text-dim">Desktop app:</span>
        <PlatformLink kind="windows-setup" icon={<WindowsLogoIcon size={15} weight="fill" aria-hidden="true" />} label="Windows" />
        <PlatformLink kind="macos" icon={<AppleLogo size={15} weight="fill" aria-hidden="true" />} label="macOS" />
      </div>
    </div>
  );
}

/** The first-run warnings, as plain steps. Static text for everyone; the download captions link here. */
export function FirstRun({ className = "", wide = false }: { className?: string; wide?: boolean }) {
  const steps = "mt-3 list-decimal space-y-1.5 pl-5 text-[14px] leading-relaxed text-dim marker:font-mono marker:text-dim";
  return (
    <div id="first-run" className={`scroll-mt-20 ${className}`}>
      <h2 className="text-2xl font-semibold tracking-tight text-strong">If your system shows a warning</h2>
      <div className={`mt-6 grid grid-cols-1 gap-x-10 gap-y-8 ${wide ? "md:grid-cols-2" : ""}`}>
      <div>
        <h3 className="text-base font-semibold text-strong">Windows says it protected your PC</h3>
        <p className="mt-2 text-[14px] leading-relaxed text-dim">
          Pled Setup is not code-signed yet, so SmartScreen warns about any file it has not seen often. The warning is
          about the missing signature, not about what the file does. The sha256 next to each file lets you check it.
        </p>
        <ol className={steps}>
          <li>Open the downloaded <code className="font-mono text-fg">.exe</code>. A blue box says <q>Windows protected your PC</q>.</li>
          <li>Click <strong className="font-semibold text-fg">More info</strong>.</li>
          <li>Click <strong className="font-semibold text-fg">Run anyway</strong>. The installer starts.</li>
        </ol>
      </div>
      <div>
        <h3 className="text-base font-semibold text-strong">macOS says it could not verify Pled</h3>
        <p className="mt-2 text-[14px] leading-relaxed text-dim">
          The app is not notarized by Apple yet, so Gatekeeper blocks the first launch. It asks once per install.
        </p>
        <ol className={steps}>
          <li>Open the downloaded <code className="font-mono text-fg">.dmg</code> and drag Pled to Applications.</li>
          <li>Open Pled. A box says <q>Apple could not verify</q> Pled is free of malware. Click Done.</li>
          <li>Open <strong className="font-semibold text-fg">System Settings</strong>, then <strong className="font-semibold text-fg">Privacy &amp; Security</strong>.</li>
          <li>Scroll to Security, click <strong className="font-semibold text-fg">Open Anyway</strong> next to Pled and confirm.</li>
        </ol>
      </div>
      </div>
    </div>
  );
}
