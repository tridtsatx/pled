// Build-time only: renders each page to static HTML (prerender.mjs writes the files).
import { renderToStaticMarkup } from "react-dom/server";
import App from "./App";
import Harness from "./pages/Harness";
import Ide from "./pages/Ide";
import Relay from "./pages/Relay";
import Telemetry from "./pages/Telemetry";
import Windows from "./pages/Windows";

export const PAGES = {
  "/": { title: "Pled: Pled your case, not your wallet", element: <App /> },
  "/harness": { title: "Pled Harness: the coding agent on its own", element: <Harness /> },
  "/ide": { title: "Pled IDE: an editor with the agent built in", element: <Ide /> },
  "/telemetry": { title: "Pled telemetry: what is sent, and how to delete it", element: <Telemetry /> },
  "/relay": { title: "Pled relay: run your own", element: <Relay /> },
  "/windows": { title: "Pled on Windows and WSL2", element: <Windows /> },
} as const;

export function render(path: keyof typeof PAGES): string {
  return renderToStaticMarkup(PAGES[path].element);
}
