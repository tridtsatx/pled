// After `vite build` (client: CSS + client.ts) and `vite build --ssr src/entry-server.tsx`:
// render every page into a copy of dist/index.html (its own <title>), preload the fonts the
// first screen needs, and write .gz copies for nginx's gzip_static (Cloudflare does
// brotli/zstd for visitors itself).
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { constants, gzipSync } from "node:zlib";
import { PAGES, render } from "./dist-ssr/entry-server.js";

const template = readFileSync("dist/index.html", "utf8");
if (!template.includes("<!--app-->")) throw new Error("dist/index.html has no <!--app--> slot");

const assets = readdirSync("dist/assets");
const fonts = [
  /^ibm-plex-sans-latin-400-normal-.*\.woff2$/,
  /^ibm-plex-sans-latin-600-normal-.*\.woff2$/,
  /^jetbrains-mono-latin-wght-normal-.*\.woff2$/,
].map((re) => assets.find((name) => re.test(name)));
if (fonts.some((f) => !f)) throw new Error(`a preload font is missing: ${fonts}`);
const preload = fonts.map((f) => `<link rel="preload" href="/assets/${f}" as="font" type="font/woff2" crossorigin>`).join("");

const gz = (path) => writeFileSync(`${path}.gz`, gzipSync(readFileSync(path), { level: constants.Z_BEST_COMPRESSION }));
for (const [path, page] of Object.entries(PAGES)) {
  const html = template
    .replace(/<title>[^<]*<\/title>/, `<title>${page.title}</title>`)
    .replace("<!--app-->", render(path))
    .replace("</head>", `${preload}</head>`);
  const dir = path === "/" ? "dist" : `dist${path}`;
  mkdirSync(dir, { recursive: true });
  writeFileSync(`${dir}/index.html`, html);
  gz(`${dir}/index.html`);
  console.log(`${path}: ${html.length} bytes`);
}
gz("dist/pled.svg");
for (const name of assets) if (/\.(js|css|svg)$/.test(name)) gz(`dist/assets/${name}`);
