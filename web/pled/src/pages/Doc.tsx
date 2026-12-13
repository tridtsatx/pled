import type { ReactNode } from "react";
import { Footer, Header } from "../components/Shared";

/** A plain text page: heading, lead, then sections at a readable width. */
export function DocPage({ title, lead, children }: { title: string; lead: ReactNode; children: ReactNode }) {
  return (
    <>
      <Header />
      <main className="mx-auto max-w-3xl px-5 pt-12 pb-24 md:pt-16">
        <h1 className="text-4xl font-semibold tracking-tight text-balance text-strong md:text-5xl">{title}</h1>
        <p className="mt-6 text-lg leading-relaxed text-dim">{lead}</p>
        {children}
      </main>
      <Footer />
    </>
  );
}

export function DocSection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="mt-14 border-t border-line pt-8">
      <h2 className="text-2xl font-semibold tracking-tight text-strong">{title}</h2>
      <div className="mt-4 space-y-4 leading-relaxed text-dim">{children}</div>
    </section>
  );
}

export function Code({ children }: { children: ReactNode }) {
  return <code className="rounded-[2px] bg-surface px-1 py-0.5 font-mono text-[0.9em] text-fg">{children}</code>;
}

/** A multi-line block (several lines or a config snippet); one-liners to copy use CopyCommand. */
export function Block({ children }: { children: string }) {
  return (
    <pre className="overflow-x-auto rounded-[2px] border border-line bg-side px-4 py-3 font-mono text-[12px] leading-relaxed text-strong">
      <code>{children}</code>
    </pre>
  );
}

/** Two-column facts: a label and what it says. */
export function Facts({ rows }: { rows: [ReactNode, ReactNode][] }) {
  return (
    <dl className="border-b border-line">
      {rows.map(([k, v], i) => (
        <div key={i} className="grid grid-cols-1 gap-x-6 gap-y-1 border-t border-line py-3 sm:grid-cols-[13rem_minmax(0,1fr)]">
          <dt className="text-strong">{k}</dt>
          <dd>{v}</dd>
        </div>
      ))}
    </dl>
  );
}
