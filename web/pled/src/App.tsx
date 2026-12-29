import type { ReactNode } from "react";
import {
  ArrowRight,
  Code,
  DeviceMobile,
  Gift,
  GitDiff,
  Lightning,
  Plugs,
  TerminalWindow,
  AppWindow,
  TreeStructure,
} from "@phosphor-icons/react";
import { PledMark } from "./components/PledMark";
import { Screenshot, type Shot } from "./components/Screenshot";
import { SHOTS } from "./pages/Harness";
import { FirstRun, GetHarness } from "./components/Get";
import { Footer, Header, Platforms, Reveal, StageTag } from "./components/Shared";
import { COIN, KEY, PixelSprite, RUNNER, SLEEP } from "./components/PixelSprite";
// The provider marks Pled's GUI ships (monochrome, currentColor).
import openai from "./assets/brand/openai.svg?raw";
import openrouter from "./assets/brand/openrouter.svg?raw";
import devin from "./assets/brand/devin.svg?raw";
import qwen from "./assets/brand/qwen.svg?raw";
import deepseek from "./assets/brand/deepseek.svg?raw";
import ollama from "./assets/brand/ollama.svg?raw";

// The site answers curl/wget with the installer and browsers with this page (nginx.conf).
function Hero() {
  return (
    <section className="mx-auto grid max-w-6xl grid-cols-1 items-center gap-12 px-5 pt-16 pb-20 md:grid-cols-[minmax(0,1.25fr)_minmax(0,1fr)] md:pt-24 md:pb-28">
      <div>
        <h1 className="text-4xl leading-[1.05] font-semibold tracking-tight text-balance text-strong md:text-6xl">
          Pled your case,
          <br />
          <span className="text-dim">not your wallet.</span>
        </h1>
        <p className="mt-6 max-w-[46ch] text-lg leading-relaxed text-dim">
          One coding agent in two editions: on its own for tinkering, or built into an editor for daily
          engineering.
        </p>
        <div className="mt-9 flex flex-wrap gap-3">
          <a href="#install" className="tap inline-flex items-center gap-2 rounded-[2px] bg-cta px-5 py-3 text-sm font-semibold whitespace-nowrap text-accent-ink no-underline">
            Install Harness <ArrowRight size={16} weight="bold" />
          </a>
          <a href="#editions" className="tap outline-btn inline-flex items-center rounded-[2px] border border-line2 px-5 py-3 text-sm font-semibold whitespace-nowrap text-strong no-underline">
            Compare editions
          </a>
        </div>
      </div>
      <div className="mx-auto">
        <PledMark size={300} weave radius={6} />
      </div>
    </section>
  );
}

type Trait = { icon: ReactNode; text: string };

/** From md up the two cards share four grid rows (header, text, screenshot, footer) through
    subgrid, so each part starts at the same height whatever its content needs. Below md the
    cards stack and each is its own block. */
function EditionCard(props: {
  badge: "prompt" | "braces";
  href: string;
  name: string;
  audience: string;
  description: string;
  traits: Trait[];
  /** The edition's real screenshot, or the label of an honest placeholder while none exists. */
  shot: Shot | string;
  status: string;
  mac: boolean;
  /** Show the Windows chip; the native build is a beta. */
  windows?: boolean;
  /** Tag Linux and macOS as a preview. */
  preview?: boolean;
  footer: ReactNode;
}) {
  const pad = "px-5 sm:px-6";
  return (
    <article className="rounded-[3px] border border-line bg-surface md:row-span-4 md:grid md:grid-cols-1 md:grid-rows-[subgrid]">
      {/* The weave is the brand's own texture (a pled is a blanket), so it marks the edition header.
          The header is a size container: "View more" sits beside the title when there is room
          and drops below it, full width, when there is not. */}
      <div className={`weave @container border-b border-line py-6 ${pad}`}>
        <div className="grid grid-cols-[auto_minmax(0,1fr)] items-start gap-x-4 gap-y-5 @[28rem]:grid-cols-[auto_minmax(0,1fr)_auto]">
          <PledMark size={56} badge={props.badge} radius={4} className="size-14" />
          <div className="min-w-0">
            <h3 className="text-2xl leading-8 font-semibold tracking-tight text-strong">{props.name}</h3>
            <p className="mt-1 font-mono text-[13px] leading-5 text-accent">{props.audience}</p>
          </div>
          <a
            href={props.href}
            className="tap outline-btn col-span-full inline-flex items-center justify-between gap-2 rounded-[2px] border border-line2 px-3 py-2 text-sm font-semibold whitespace-nowrap text-strong no-underline @[28rem]:col-span-1 @[28rem]:self-center"
          >
            View more <ArrowRight size={14} weight="bold" />
          </a>
        </div>
      </div>
      <div className={`pt-6 ${pad}`}>
        <p className="max-w-[52ch] leading-relaxed text-fg">{props.description}</p>
        <ul className="mt-6 grid gap-3">
          {props.traits.map((t) => (
            <li key={t.text} className="flex items-start gap-3 text-[15px] text-dim">
              <span className="mt-0.5 text-accent" aria-hidden="true">{t.icon}</span>
              <span>{t.text}</span>
            </li>
          ))}
        </ul>
      </div>
      <div className={`pt-6 ${pad}`}>
        {typeof props.shot === "string" ? (
          // No screenshot yet: a labeled slot with the size of a real one, nothing faked.
          <div className="flex aspect-[2400/1543] items-center justify-center rounded-[3px] border border-dashed border-line2 bg-side px-6 text-center text-sm text-dim">
            {props.shot}
          </div>
        ) : (
          <Screenshot shot={props.shot} />
        )}
      </div>
      <div className={`pt-8 pb-6 ${pad}`}>
        <div className="flex items-center justify-between text-sm">
          <span className="font-semibold text-strong">{props.status}</span>
          <Platforms mac={props.mac} windows={props.windows} preview={props.preview} />
        </div>
        {props.footer}
      </div>
    </article>
  );
}

function Editions() {
  const icon = (I: typeof Gift) => <I size={18} weight="duotone" />;
  return (
    <section id="editions" className="mx-auto max-w-6xl scroll-mt-20 px-5 py-20">
      <Reveal>
        <h2 className="text-3xl font-semibold tracking-tight text-balance text-strong md:text-4xl">Two editions, one agent.</h2>
        <p className="mt-3 max-w-[60ch] text-dim">
          Both run the same agent with the same keys and sessions. Pick the window you want to work in.
        </p>
      </Reveal>
      <div className="mt-10 grid grid-cols-1 gap-6 md:grid-cols-2 md:gap-y-0">
        <EditionCard
          badge="prompt"
          href="/harness"
          name="Pled Harness"
          audience="For AI enthusiasts"
          description="The standalone agent. Work in the desktop app or run a single turn from a script. A background daemon keeps sessions running after you close the window."
          traits={[
            { icon: icon(Gift), text: "Free models one click away, or bring your own keys" },
            { icon: icon(TreeStructure), text: "Subagents, plans and background tasks" },
            { icon: icon(DeviceMobile), text: "Steer sessions from your phone, end-to-end encrypted" },
            { icon: icon(Lightning), text: "One Rust binary, no runtime to install" },
          ]}
          shot={SHOTS[0]}
          status="Available now"
          mac
          windows
          preview
          footer={<GetHarness compact className="mt-4" />}
        />
        <EditionCard
          badge="braces"
          href="/ide"
          name="Pled IDE"
          audience="For engineers working with AI"
          description="A native, GPU-rendered editor with the Harness agent built in, so reviewing a change and asking for the next one happen in one place."
          traits={[
            { icon: icon(Code), text: "Language tooling for Java, Rust, TypeScript and SQL: analysis, refactors, debugger" },
            { icon: icon(GitDiff), text: "Agent edits land as reviewable diffs next to your code" },
            { icon: icon(Plugs), text: "Same daemon, keys and sessions as Harness" },
            { icon: icon(Lightning), text: "Opens large projects fast and stays light on memory" },
          ]}
          shot="Screenshots of Pled IDE: coming with the first release"
          status="In development"
          mac={false}
          footer={
            <p className="mt-4 flex h-11 items-center rounded-[2px] border border-dashed border-line2 px-4 text-sm text-dim">
              Ships through the same installer.
            </p>
          }
        />
      </div>
    </section>
  );
}

function Core() {
  const clients = [
    { icon: <TerminalWindow size={20} weight="duotone" />, label: "Headless CLI" },
    { icon: <AppWindow size={20} weight="duotone" />, label: "Desktop app" },
    { icon: <Code size={20} weight="duotone" />, label: "Pled IDE" },
    { icon: <DeviceMobile size={20} weight="duotone" />, label: "Your phone" },
  ];
  const providers: [string, string | null][] = [
    ["OpenAI", openai],
    ["OpenRouter", openrouter],
    ["Devin", devin],
    ["Qwen", qwen],
    ["DeepSeek", deepseek],
    ["Ollama", ollama],
    ["any OpenAI-compatible", null],
  ];
  return (
    <section className="border-y border-line bg-side">
      <div className="mx-auto max-w-6xl px-5 py-20">
        <Reveal>
          <h2 className="text-3xl font-semibold tracking-tight text-balance text-strong md:text-4xl">Same agent underneath.</h2>
          <p className="mt-3 max-w-[62ch] text-dim">
            Start a task in the desktop app, review it in the editor, approve it from{" "}
            <a className="link" href="/rc">your phone</a>. One daemon keeps your sessions in sync across clients.
          </p>
        </Reveal>
        <Reveal delay={0.08} className="mt-12">
          <div className="grid grid-cols-2 gap-3 md:grid-cols-4">
            {clients.map((c) => (
              <div key={c.label} className="flex items-center gap-3 rounded-[2px] border border-line bg-surface px-4 py-3 text-sm text-strong">
                <span className="text-accent" aria-hidden="true">{c.icon}</span>
                {c.label}
              </div>
            ))}
          </div>
          <div className="mx-auto h-10 w-px bg-line2" />
          <div className="mx-auto max-w-xl rounded-[3px] border border-line2 bg-surface px-6 py-5 text-center">
            <div className="font-mono text-sm font-semibold text-strong">pled daemon</div>
            <div className="mt-1 text-sm text-dim">sessions, tools, memory, permissions</div>
          </div>
          <div className="mx-auto h-10 w-px bg-line2" />
          <div className="flex flex-wrap justify-center gap-2">
            {providers.map(([name, svg]) => (
              <span key={name} className="flex items-center gap-2 rounded-[2px] border border-line px-3 py-1.5 font-mono text-[13px] text-dim">
                {svg && <span className="brand-icon text-fg" aria-hidden="true" dangerouslySetInnerHTML={{ __html: svg }} />}
                {name}
              </span>
            ))}
          </div>
        </Reveal>
      </div>
    </section>
  );
}

function Wallet() {
  const items = [
    {
      sprite: COIN,
      fps: 7,
      label: "A coin spinning",
      title: "Free, for good",
      text: "Both editions are free, with no paid tier and no account. Free models are one click away in setup. Pled lives on voluntary donations.",
    },
    {
      sprite: KEY,
      fps: 6,
      label: "A key with a glint",
      title: "Your keys, your bill",
      text: "Pled talks to providers directly with your keys, so you pay their price and nothing on top.",
    },
    {
      sprite: SLEEP,
      fps: 4,
      label: "A moon with z's drifting up",
      title: "Idle means idle",
      text: "Nothing ticks while a session waits for you: the daemon runs no timers and polls nothing.",
    },
    {
      sprite: RUNNER,
      fps: 11,
      size: 150,
      label: "A runner",
      title: "About 150 MB of its own memory",
      text: "The daemon and the desktop app together, measured on Linux. Every cache states its cap and its owner.",
    },
  ];
  return (
    <section className="mx-auto max-w-6xl px-5 py-20">
      <Reveal>
        <h2 className="text-3xl font-semibold tracking-tight text-balance text-strong md:text-4xl">Cheap where it counts.</h2>
      </Reveal>
      <div className="mt-10 grid grid-cols-1 gap-6 sm:grid-cols-2 lg:grid-cols-4">
        {items.map((it, i) => (
          <Reveal key={it.title} delay={0.05 * i}>
            <div className="flex aspect-[4/3] items-center justify-center rounded-[3px] border border-line bg-surface">
              <PixelSprite frames={it.sprite} fps={it.fps} size={it.size ?? 120} label={it.label} />
            </div>
            <h3 className="mt-5 font-semibold text-strong">{it.title}</h3>
            <p className="mt-2 text-[15px] leading-relaxed text-dim">{it.text}</p>
          </Reveal>
        ))}
      </div>
    </section>
  );
}

function Install() {
  const more = [
    ["Read the script first", "| sh -s -- --peek"],
    ["Build from source", "| sh -s -- --build"],
    ["Remove", "| sh -s -- uninstall"],
  ];
  return (
    <section id="install" className="mx-auto grid max-w-6xl scroll-mt-20 grid-cols-1 gap-10 px-5 pt-4 pb-24 md:grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)] md:items-start">
      <Reveal>
        <h2 className="text-3xl font-semibold tracking-tight text-balance text-strong md:text-4xl">Install Harness.</h2>
        <p className="mt-3 max-w-[44ch] text-dim">
          On Windows and macOS, download the installer. On Linux, run one line: it picks the build for your CPU and
          libc, checks its sha256 and never asks for sudo.
        </p>
      </Reveal>
      <Reveal delay={0.08}>
        <div className="mb-3 flex flex-wrap items-center gap-x-3 gap-y-1.5 text-sm text-strong">
          <span className="inline-flex items-center gap-2">
            Linux and macOS <StageTag stage="preview" />
          </span>
          <span aria-hidden="true" className="text-dim">·</span>
          <span className="inline-flex items-center gap-2">
            Windows <StageTag stage="beta" />
          </span>
        </div>
        <GetHarness />
        <p className="mt-3 text-[13px] leading-relaxed text-dim">
          The guide for <a className="link" href="/windows">Windows and WSL2</a> covers the stable setups.
        </p>
        <div className="mt-8 text-sm text-strong">The terminal script, for Linux and macOS</div>
        <dl className="mt-3 grid grid-cols-1 gap-x-6 gap-y-3 sm:grid-cols-3">
          {more.map(([label, args]) => (
            <div key={label} className="rounded-[2px] border border-line px-4 py-3">
              <dt className="text-sm text-strong">{label}</dt>
              <dd className="mt-1 font-mono text-[12.5px] text-dim">{args}</dd>
            </div>
          ))}
        </dl>
        <FirstRun className="mt-12" />
      </Reveal>
    </section>
  );
}

export default function App() {
  return (
    <>
      <Header />
      <main>
        <Hero />
        <Editions />
        <Core />
        <Wallet />
        <Install />
      </main>
      <Footer />
    </>
  );
}
