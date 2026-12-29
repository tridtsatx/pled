// Build-time only: renders each page to static HTML (prerender.mjs writes the files).
import type { ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import App from "./App";
import Harness from "./pages/Harness";
import Ide from "./pages/Ide";
import Relay from "./pages/Relay";
import RemoteControl from "./pages/RemoteControl";
import Telemetry from "./pages/Telemetry";
import Windows from "./pages/Windows";

export { SITE_HOST } from "./components/Shared";

export interface PageMeta {
  title: string;
  description: string;
  ogType: "website" | "article";
  breadcrumb?: string;
  element: ReactElement;
}

export const PAGES = {
  "/": {
    title: "Pled: Pled your case, not your wallet",
    description:
      "Pled: a free, open-source coding agent in two editions. Harness for AI enthusiasts, IDE for software engineers working with AI.",
    ogType: "website",
    element: <App />,
  },
  "/harness": {
    title: "Pled Harness: the coding agent on its own",
    description:
      "Standalone Rust coding agent with a desktop app, headless CLI, background daemon, subagents and encrypted remote control for Linux, macOS and Windows.",
    ogType: "website",
    breadcrumb: "Pled Harness",
    element: <Harness />,
  },
  "/ide": {
    title: "Pled IDE: an editor with the agent built in",
    description:
      "Native GPU-rendered editor with the Pled Harness agent built in. Language tooling for Java, Rust, TypeScript and SQL, and reviewable in-place diffs.",
    ogType: "website",
    breadcrumb: "Pled IDE",
    element: <Ide />,
  },
  "/telemetry": {
    title: "Pled telemetry: what is sent, and how to delete it",
    description:
      "How Pled Harness handles privacy: opt-in anonymous usage reports, the daily active-install heartbeat, what is never sent, retention limits and deletion.",
    ogType: "article",
    breadcrumb: "Telemetry",
    element: <Telemetry />,
  },
  "/rc": {
    title: "Pled Remote Control: steer sessions from your browser or phone",
    description:
      "Drive Pled Harness sessions from any browser at rc.pled.sh or the Android app. End-to-end encrypted with Noise, one-time QR pairing, and self-hostable relay.",
    ogType: "website",
    breadcrumb: "Remote Control",
    element: <RemoteControl />,
  },
  "/relay": {
    title: "Pled relay: run your own",
    description:
      "Self-host the open-source Pled remote control relay using a single static binary or Docker. End-to-end encrypted framing, TLS proxy config and env options.",
    ogType: "article",
    breadcrumb: "Run your own relay",
    element: <Relay />,
  },
  "/windows": {
    title: "Pled on Windows and WSL2",
    description:
      "Install and run Pled Harness on Windows 10/11: native beta build with rush-p shell, running inside WSL2, or driving a remote daemon from Windows.",
    ogType: "article",
    breadcrumb: "Windows and WSL2",
    element: <Windows />,
  },
} as const satisfies Record<string, PageMeta>;

export function render(path: keyof typeof PAGES): string {
  return renderToStaticMarkup(PAGES[path].element);
}
