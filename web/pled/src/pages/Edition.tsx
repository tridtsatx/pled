import type { ReactNode } from "react";
import { ArrowLeft } from "@phosphor-icons/react";
import { PledMark } from "../components/PledMark";
import { Screenshot, type Shot } from "../components/Screenshot";
import { Footer, Header, Platforms } from "../components/Shared";

export type Feature = { title: string; text: ReactNode; detail?: string };
export type { Shot };

function Shots({ shots }: { shots: Shot[] }) {
  const [hero, ...rest] = shots;
  return (
    <>
      <Screenshot shot={hero} eager />
      {hero.caption && <p className="mt-3 text-sm leading-relaxed text-dim">{hero.caption}</p>}
      <ul className="mt-8 grid grid-cols-1 gap-x-6 gap-y-8 md:grid-cols-2">
        {rest.map((shot) => (
          <li key={shot.src}>
            <Screenshot shot={shot} />
            <p className="mt-3 text-sm leading-relaxed text-dim">{shot.caption}</p>
          </li>
        ))}
      </ul>
    </>
  );
}

/** The layout both edition pages share: hero, a screenshot slot, features, a closing block. */
export function EditionPage(props: {
  badge: "prompt" | "braces";
  name: string;
  audience: string;
  lead: string;
  status: string;
  mac: boolean;
  /** Show the Windows chip; the native build is a beta. */
  windows?: boolean;
  /** Tag Linux and macOS as a preview. */
  preview?: boolean;
  action: ReactNode;
  /** Screenshots (the first is the hero), or a label while none exist yet. */
  shots: Shot[] | string;
  features: Feature[];
  closing: ReactNode;
}) {
  return (
    <>
      <Header />
      <main>
        <section className="mx-auto max-w-6xl px-5 pt-10 pb-16 md:pt-14">
          <a href="/#editions" className="link inline-flex items-center gap-1.5 text-sm text-dim no-underline">
            <ArrowLeft size={14} /> All editions
          </a>
          <div className="mt-8 grid grid-cols-1 items-start gap-10 md:grid-cols-[minmax(0,1.3fr)_minmax(0,1fr)]">
            <div>
              <div className="flex items-center gap-5">
                <PledMark size={88} badge={props.badge} radius={5} />
                <div>
                  <h1 className="text-4xl font-semibold tracking-tight text-balance text-strong md:text-5xl">{props.name}</h1>
                  <p className="mt-2 font-mono text-sm text-accent">{props.audience}</p>
                </div>
              </div>
              <p className="mt-8 max-w-[52ch] text-lg leading-relaxed text-dim">{props.lead}</p>
            </div>
            <div className="rounded-[3px] border border-line bg-surface p-6">
              <div className="flex items-center justify-between text-sm">
                <span className="font-semibold text-strong">{props.status}</span>
                <Platforms mac={props.mac} windows={props.windows} preview={props.preview} />
              </div>
              <div className="mt-4">{props.action}</div>
            </div>
          </div>
        </section>

        <section className="mx-auto max-w-6xl px-5">
          {typeof props.shots === "string" ? (
            // No screenshots yet: a labeled slot, nothing faked.
            <div className="flex aspect-[16/9] items-center justify-center rounded-[3px] border border-dashed border-line2 bg-surface text-sm text-dim">
              {props.shots}
            </div>
          ) : (
            <Shots shots={props.shots} />
          )}
        </section>

        <section className="mx-auto max-w-6xl px-5 py-20">
          <dl className="grid grid-cols-1 gap-x-12 md:grid-cols-2">
            {props.features.map((f) => (
              <div key={f.title} className="border-t border-line py-7">
                <dt className="text-lg font-semibold text-strong">{f.title}</dt>
                <dd className="mt-2 max-w-[54ch] leading-relaxed text-dim">{f.text}</dd>
                {f.detail && <dd className="mt-3 font-mono text-[13px] text-fg">{f.detail}</dd>}
              </div>
            ))}
          </dl>
        </section>

        <section className="mx-auto max-w-6xl px-5 pb-24">{props.closing}</section>
      </main>
      <Footer />
    </>
  );
}
