import { FirstRun, GetHarness } from "../components/Get";
import { CopyCommand, INSTALL, INSTALL_WINDOWS } from "../components/Shared";
import type { Shot } from "../components/Screenshot";
import { EditionPage } from "./Edition";

/** The first is the hero; the home page card shows it too. */
export const SHOTS: Shot[] = [
  {
    src: "/shots/desktop-session.webp",
    width: 2400,
    height: 1543,
    alt: "Pled Harness desktop app: a finished session in which the agent added a command-line flag, edited two files and ran the tests, with the test output open.",
    caption: "Real app and real tool runs; the demo model's replies were scripted for these shots.",
  },
  {
    src: "/shots/desktop-permission.webp",
    width: 2400,
    height: 1543,
    alt: "A permission request in the desktop app showing the exact diff of an edit, with Apply, Apply edits this session and Reject buttons.",
    caption: "Every edit is shown as the diff it will make, and waits for your answer.",
  },
  {
    src: "/shots/desktop-context.webp",
    width: 2400,
    height: 1543,
    alt: "The context view: a bar of how the model's window is filled and a list of context chunks with their token counts and pruning suggestions.",
    caption: "See what each part of the context costs, and prune what is stale.",
  },
  {
    src: "/shots/desktop-model-picker.webp",
    width: 2400,
    height: 1543,
    alt: "The model picker listing providers and their models, including a group of free models.",
    caption: "Switch models in the middle of a session; free ones are in the list.",
  },
];

export default function Harness() {
  return (
    <EditionPage
      badge="prompt"
      name="Pled Harness"
      audience="For AI enthusiasts"
      lead="Work in the desktop app or run Pled without a display. Run a single turn from a script, connect your editor over ACP or steer a session from your phone."
      status="Available now"
      preview
      mac
      windows
      action={<GetHarness />}
      shots={SHOTS}
      features={[
        {
          title: "Sessions that outlive the window",
          text: "The daemon keeps working when you close the desktop app. Reopen a session to see the full transcript and pick up where you left off.",
          detail: "pled -c   continue this folder's last session",
        },
        {
          title: "Any model you like",
          text: "Free models are one click away. Or bring your own keys for OpenAI, OpenRouter, Devin, Qwen, DeepSeek, a local Ollama or LM Studio, or any OpenAI-compatible endpoint.",
          detail: "pled setup <file>   apply a shared setup",
        },
        {
          title: "Agents that cooperate",
          text: "Subagents, plans and background tasks. Edits are anchored to line hashes, so two agents never silently overwrite each other's work.",
        },
        {
          title: "Steer it from your phone",
          text: (
            <>
              Pair a phone or browser once with <a className="link" href="/rc">Remote Control</a> and keep working from
              anywhere. Everything is end-to-end encrypted; the relay forwards bytes it cannot read, and you can{" "}
              <a className="link" href="/relay">run your own</a>.
            </>
          ),
        },
        {
          title: "You stay in charge",
          text: "Permission modes from asking about everything to plan-only, a plain-language reason for every request, and a view of what each part of the context costs.",
        },
        {
          title: "Light on your machine",
          text: "One Rust binary, no runtime. The daemon and the desktop app take about 150 MB of their own memory and run no timers while you are away.",
        },
        {
          title: "PDFs and Office files",
          text: "The agent reads PDFs, Word, PowerPoint and Excel files as text, with page images where a figure or a scan needs one, and can build .docx, .pptx and .xlsx files from a short XML description.",
        },
        {
          title: "Freehand mode",
          text: "An opt-in profile for strong models: a shell, a short prompt and the model managing its own context. Edits through the shell skip the edit tool's conflict checks and the Changes panel.",
        },
      ]}
      closing={
        <>
        <FirstRun wide />
        <div className="mt-16 rounded-[3px] border border-line bg-surface p-7">
          <h2 className="text-2xl font-semibold tracking-tight text-strong">Install in one line.</h2>
          <p className="mt-2 max-w-[60ch] text-dim">
            The script picks the build for your CPU and libc, checks its sha256 and adds a launcher for desktop builds.
            Updates and removal use the same command with <code className="font-mono text-fg">sh -s -- update</code> or{" "}
            <code className="font-mono text-fg">sh -s -- uninstall</code>.
          </p>
          <CopyCommand command={INSTALL} windows={INSTALL_WINDOWS} className="mt-5" />
        </div>
        </>
      }
    />
  );
}
