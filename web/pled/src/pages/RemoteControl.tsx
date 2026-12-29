import { ArrowSquareOut, DeviceMobile, DownloadSimple, Globe, ShieldCheck } from "@phosphor-icons/react";
import { CopyCommand } from "../components/Shared";
import { Screenshot, type Shot } from "../components/Screenshot";
import { Code, DocPage, DocSection, Facts } from "./Doc";

const WEB_RC_SHOT: Shot = {
  src: "/shots/rc-web-session.webp",
  width: 1440,
  height: 900,
  alt: "Pled Remote Control in the browser: paired host, live session transcript, branch pill and composer",
};

const ANDROID_RC_SHOT: Shot = {
  src: "/shots/rc-android-session.webp",
  width: 1080,
  height: 2400,
  alt: "Pled Remote Control Android app: paired host session list on a dark Graphite theme",
};

export default function RemoteControl() {
  return (
    <DocPage
      title="Remote Control"
      lead="Drive your Pled Harness sessions from any browser or Android phone. Approve edits, follow streaming output, answer questions and steer turns over an end-to-end encrypted link. Your daemon opens one outbound connection, so you never expose a port."
    >
      <div className="mt-8 flex flex-wrap items-center gap-3">
        <a
          href="https://rc.pled.sh"
          className="tap inline-flex h-11 items-center justify-center gap-2 rounded-[2px] bg-cta px-5 text-sm font-semibold whitespace-nowrap text-accent-ink no-underline"
        >
          <Globe size={16} weight="bold" aria-hidden="true" />
          Open Web RC
          <ArrowSquareOut size={15} weight="bold" aria-hidden="true" />
        </a>
        <span data-platform="android-rc" className="inline-flex">
          <a
            href="/download/latest/android-rc"
            className="tap outline-btn inline-flex h-11 items-center justify-center gap-2 rounded-[2px] border border-line2 bg-surface px-5 text-sm font-semibold whitespace-nowrap text-strong no-underline"
          >
            <DeviceMobile size={16} weight="bold" aria-hidden="true" />
            Download Android APK
            <DownloadSimple size={16} weight="bold" aria-hidden="true" />
          </a>
          <span
            data-soon
            className="inline-flex h-11 items-center gap-2 rounded-[2px] border border-dashed border-line2 px-5 text-sm whitespace-nowrap text-dim"
          >
            <DeviceMobile size={16} aria-hidden="true" />
            Android APK: soon
          </span>
        </span>
      </div>
      <p className="mt-3 text-[13px] leading-relaxed text-dim">
        Web client at <a className="link font-mono" href="https://rc.pled.sh">rc.pled.sh</a>. Android builds ship as{" "}
        <Code>arm64-v8a</Code> APKs with sha256 checksums in <a className="link" href="/download/">pled.sh/download/</a>.
      </p>

      <DocSection title="Interface previews">
        <div className="grid grid-cols-1 items-start gap-6 sm:grid-cols-[minmax(0,1.6fr)_minmax(0,0.474fr)]">
          <figure className="m-0">
            <Screenshot shot={WEB_RC_SHOT} eager />
            <figcaption className="mt-2.5 text-[13px] text-dim">
              Browser client (<Code>rc.pled.sh</Code>): transcript, diffs, approvals and composer.
            </figcaption>
          </figure>
          <figure className="mx-auto m-0 w-full max-w-[220px] sm:max-w-none">
            <Screenshot shot={ANDROID_RC_SHOT} eager />
            <figcaption className="mt-2.5 text-[13px] text-dim">
              Android app: mobile session view and one-tap permission replies.
            </figcaption>
          </figure>
        </div>
      </DocSection>

      <DocSection title="Pair in three steps">
        <p>Start on the computer or server where your Pled Harness daemon runs:</p>
        <CopyCommand command="pled remote pair" />
        <Facts
          rows={[
            [
              "1. Start pairing",
              <>
                Run <Code>pled remote pair</Code>. It enables remote control if it was off, waits for the relay, and prints a QR code, a one-time <Code>pled://pair/1/…</Code> code and a deep link. Each code works once and expires after 10 minutes.
              </>,
            ],
            [
              "2. Open a client",
              <>
                Open <a className="link" href="https://rc.pled.sh">rc.pled.sh</a> or the Android app. Scan the QR code, follow the deep link, or paste the pairing code into the Hosts dialog.
              </>,
            ],
            [
              "3. Verify fingerprint",
              <>
                Check that the room ID and host key fingerprint shown on your device match the terminal, then confirm pairing. Revoke any device later with <Code>pled remote revoke &lt;name|id&gt;</Code>.
              </>,
            ],
          ]}
        />
        <p className="text-[13px] text-dim">
          List paired devices at any time with <Code>pled remote devices</Code>.
        </p>
      </DocSection>

      <DocSection title="End-to-end encrypted with Noise">
        <div className="flex items-start gap-3 rounded-[3px] border border-line bg-surface p-4 text-[14px] text-fg">
          <ShieldCheck size={20} weight="duotone" className="mt-0.5 shrink-0 text-accent" aria-hidden="true" />
          <p className="m-0 leading-relaxed">
            Your daemon and your paired device perform a Noise handshake directly through the relay. The relay only
            forwards opaque ciphertext frames and never sees your prompts, code, diffs, tool output or approval
            decisions.
          </p>
        </div>
        <Facts
          rows={[
            [
              "In the browser",
              "The Noise protocol runs locally in WebAssembly. Paired host keys stay inside an encrypted IndexedDB vault backed by a non-extractable AES-GCM-256 key, or in ephemeral memory for session-only use.",
            ],
            [
              "No open ports",
              "Both sides dial out over WebSocket (wss://) to the relay, so remote control works behind home routers, NAT and corporate firewalls.",
            ],
            [
              "Strict CSP",
              "Web RC loads zero third-party scripts, fonts or analytics. Assets are self-hosted and served with a strict Content Security Policy.",
            ],
          ]}
        />
      </DocSection>

      <DocSection title="Android notes: Termux and Shizuku">
        <p>
          The Android app pairs with any desktop, WSL2 or server daemon over the relay. If you also work locally on
          Android with Termux or Shizuku, keep local shells and the remote session separate: the APK handles remote
          pairing and encrypted control without requiring root access or opening inbound ports.
        </p>
      </DocSection>

      <DocSection title="Run your own relay">
        <p>
          The public relay is <Code>wss://rc.pled.sh/v1/relay</Code>. If you want relay metadata (room names, timing,
          frame sizes and network addresses) on hardware you control, self-host the open-source relay from a single
          static binary or Docker container.
        </p>
        <p>
          <a className="link font-semibold text-strong" href="/relay">
            Run your own relay &rarr;
          </a>
        </p>
      </DocSection>
    </DocPage>
  );
}
