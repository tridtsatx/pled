import { EditionPage } from "./Edition";

export default function Ide() {
  return (
    <EditionPage
      badge="braces"
      name="Pled IDE"
      audience="For engineers working with AI"
      lead="A native, GPU-rendered editor with the Harness agent built in, so reading the code, reviewing a change and asking for the next one happen in one window."
      status="In development"
      mac={false}
      action={
        <div className="flex flex-col gap-3">
          <p className="flex h-11 items-center rounded-[2px] border border-dashed border-line2 px-4 text-sm text-dim">
            Ships through the same installer.
          </p>
          <p className="text-sm text-dim">
            Open source: <a className="link font-mono" href="https://github.com/tridtsatx/pled-ide">tridtsatx/pled-ide</a>
            , built on <a className="link font-mono" href="https://github.com/tridtsatx/pgpui">pgpui</a>, our GPUI fork.
          </p>
        </div>
      }
      shots="Screenshots of Pled IDE: coming with the first release"
      features={[
        {
          title: "The agent is part of the editor",
          text: "The Harness agent lives in a panel next to your code, on the same daemon: the same sessions, keys and settings as the terminal and the desktop app.",
        },
        {
          title: "Language tooling",
          text: "Deep Java support with analysis, refactors and a debugger, and tooling for Rust, TypeScript and SQL.",
        },
        {
          title: "Review before it lands",
          text: "Agent edits arrive as diffs next to the code they change, so you read them in context and keep or drop each one.",
        },
        {
          title: "Native and fast",
          text: "A GPU-rendered UI that opens large projects quickly and stays light on memory while it indexes them.",
        },
      ]}
      closing={
        <div className="rounded-[3px] border border-line bg-surface p-7">
          <h2 className="text-2xl font-semibold tracking-tight text-strong">Start with Harness today.</h2>
          <p className="mt-2 max-w-[60ch] text-dim">
            Pled IDE runs the same agent. Sessions you start in Harness will be there when the IDE ships, and the
            installer brings it to you.
          </p>
          <a href="/harness" className="tap mt-5 inline-flex items-center rounded-[2px] bg-cta px-5 py-3 text-sm font-semibold text-accent-ink no-underline">
            See Pled Harness
          </a>
        </div>
      }
    />
  );
}
