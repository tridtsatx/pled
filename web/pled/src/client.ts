// The only script the page runs: copy buttons, the install box, availability checks, the
// screenshot lightbox, GitHub stars and the active-install count. Everything else is prerendered HTML + CSS.
import "./index.css";

// Windows visitors get the PowerShell line where a command carries one: same chip, other text.
const nav = navigator as Navigator & { userAgentData?: { platform?: string } };
const onWindows = nav.userAgentData?.platform === "Windows" || /Windows/.test(nav.userAgent);
// iPads report a Mac user agent; they have touch points, Macs do not.
const onMac = !onWindows && (nav.userAgentData?.platform === "macOS" || (/Macintosh/.test(nav.userAgent) && nav.maxTouchPoints < 2));
if (onWindows) {
  for (const chip of document.querySelectorAll<HTMLElement>("[data-windows-command]")) {
    const code = chip.querySelector("code");
    const button = chip.querySelector<HTMLButtonElement>("button[data-copy]");
    const command = chip.dataset.windowsCommand;
    if (code && button && command) {
      code.textContent = command;
      button.dataset.copy = command;
    }
  }
}

// One listing request decides two things, both only from files the relay really holds (every
// button leads to /download/latest/<kind>):
// - Windows and macOS visitors get their download button instead of the command; the layouts share
//   one box (index.css), so the swap moves nothing;
// - the desktop-app row under the box marks each installer that is not published yet.
const installers = {
  "windows-setup": { os: "windows", file: /^pled-harness-\d+(\.\d+)*-x86_64-windows-setup\.exe$/ },
  macos: { os: "macos", file: /^pled-harness-\d+(\.\d+)*-aarch64-macos\.dmg$/ },
  "android-rc": { os: "android", file: /^pled-rc-\d+(\.\d+)*-arm64\.apk$/ },
} as const;
const mine = onWindows ? installers["windows-setup"] : onMac ? installers.macos : null;
const boxes = document.querySelectorAll<HTMLElement>("[data-get]");
const platformEls = document.querySelectorAll<HTMLElement>("[data-platform]");
if (boxes.length || platformEls.length) {
  fetch("/download/", { headers: { accept: "application/json" } })
    .then((response) => (response.ok ? response.json() : null))
    .then((body: { files?: { name?: unknown }[] } | null) => {
      if (!body?.files) return; // listing unavailable: keep the links, a guess beats hiding them
      const names = body.files.map((f) => f.name).filter((n): n is string => typeof n === "string");
      const has = (file: RegExp) => names.some((n) => file.test(n));
      if (mine && has(mine.file)) for (const box of boxes) box.dataset.os = mine.os;
      for (const [kind, { file }] of Object.entries(installers)) {
        if (has(file)) continue;
        for (const el of document.querySelectorAll<HTMLElement>(`[data-platform="${kind}"]`)) el.dataset.missing = "";
      }
    })
    .catch(() => {});
}

for (const button of document.querySelectorAll<HTMLButtonElement>("button[data-copy]")) {
  let timer: number | undefined;
  const live = button.querySelector("[aria-live]");
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(button.dataset.copy ?? "");
    } catch {
      return;
    }
    button.setAttribute("data-copied", "");
    if (live) live.textContent = "Copied";
    window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      button.removeAttribute("data-copied");
      if (live) live.textContent = "";
    }, 1600);
  });
}

// Screenshots are plain links to their files (a[data-zoom]); the first click builds one
// <dialog> and shows the image in it. Esc, the backdrop and the Close button close it, and
// a click on the image toggles actual size. Focus returns to the link (the dialog does it
// natively; the explicit focus() covers browsers that do not).
let lightbox: HTMLDialogElement | undefined;
let opener: HTMLElement | undefined;
document.addEventListener("click", (event) => {
  const link = (event.target as Element).closest<HTMLAnchorElement>("a[data-zoom]");
  if (!link || event.button || event.metaKey || event.ctrlKey || event.shiftKey) return;
  event.preventDefault();
  if (!lightbox) {
    const dialog = (lightbox = document.createElement("dialog"));
    dialog.className = "lightbox";
    dialog.setAttribute("aria-label", "Screenshot");
    dialog.innerHTML =
      '<form method="dialog"><button class="lb-close">Close</button></form><button type="button" class="lb-img" aria-label="Toggle actual size"><img alt=""></button>';
    dialog.addEventListener("click", (e) => {
      if (e.target === dialog) dialog.close();
      else if ((e.target as Element).closest(".lb-img")) dialog.toggleAttribute("data-full");
    });
    dialog.addEventListener("close", () => opener?.focus());
    document.body.append(dialog);
  }
  const image = lightbox.querySelector("img") as HTMLImageElement;
  image.src = link.href;
  image.alt = link.querySelector("img")?.alt ?? "";
  lightbox.removeAttribute("data-full");
  opener = link;
  lightbox.showModal();
});

// GitHub star count beside the GitHub mark, fetched from our own server (/v1/github).
// Stays hidden without JS, on error, or when zero. Zero third-party requests from the browser.
const formatStars = (count: number): string => {
  if (count >= 100_000) return `${Math.round(count / 1000)}k`;
  if (count >= 1000) return `${(count / 1000).toFixed(1).replace(/\.0$/, "")}k`;
  return String(count);
};
const ghStars = document.querySelector<HTMLElement>("[data-gh-stars]");
if (ghStars) {
  fetch("/v1/github", { headers: { accept: "application/json" } })
    .then((response) => (response.ok ? response.json() : null))
    .then((body: { stars?: unknown } | null) => {
      const stars = body?.stars;
      if (typeof stars === "number" && Number.isSafeInteger(stars) && stars > 0) {
        const text = ghStars.querySelector<HTMLElement>("[data-gh-stars-text]");
        if (!text) return;
        text.textContent = formatStars(stars);
        ghStars.hidden = false;
        ghStars.classList.remove("hidden");
        ghStars.classList.add("inline-flex");
        const link = ghStars.closest("a");
        if (link) link.setAttribute("aria-label", `Pled Harness source on GitHub (${stars.toLocaleString("en")} stars)`);
      }
    })
    .catch(() => {});
}

// "N active users today", after the GitHub link: the relay's count of installs seen in the last
// 24 hours. It stays hidden without JS, while the request runs, and when it fails or says zero.
const alive = document.querySelector<HTMLElement>("[data-alive]");
if (alive) {
  fetch("/v1/alive", { headers: { accept: "application/json" } })
    .then((response) => (response.ok ? response.json() : null))
    .then((body: { count?: unknown } | null) => {
      const count = body?.count;
      if (typeof count === "number" && Number.isSafeInteger(count) && count > 0) {
        const text = alive.querySelector<HTMLElement>("[data-alive-text]");
        if (!text) return;
        text.textContent = `${count.toLocaleString("en")} active ${count === 1 ? "user" : "users"} today`;
        alive.hidden = false;
      }
    })
    .catch(() => {});
}
