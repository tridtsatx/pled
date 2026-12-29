// After `vite build` (client: CSS + client.ts) and `vite build --ssr src/entry-server.tsx`:
// render every page into a copy of dist/index.html with its own SEO tags and structured data,
// emit sitemap.xml and robots.txt, and write .gz copies for nginx's gzip_static
// (Cloudflare does brotli/zstd for visitors itself).
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { constants, gzipSync } from "node:zlib";
import { PAGES, SITE_HOST, render } from "./dist-ssr/entry-server.js";

const host = SITE_HOST.replace(/^https?:\/\//, "").replace(/\/+$/, "");
const origin = `https://${host}`;
const ogImage = `${origin}/og-image.png`;
const ogImageAlt = "Pled: Pled your case, not your wallet";
const gscVerification = (process.env.VITE_GOOGLE_SITE_VERIFICATION || "").trim();

const template = readFileSync("dist/index.html", "utf8");
const titleRe = /<title>[^<]*<\/title>/;
const descRe = /<meta\s+name="description"\s+content="[^"]*"\s*\/?>/;
if (!template.includes("<!--app-->")) throw new Error("dist/index.html has no <!--app--> slot");
if (!template.includes("<!--head-->")) throw new Error("dist/index.html has no <!--head--> slot");
if (!titleRe.test(template)) throw new Error("dist/index.html has no <title> tag");
if (!descRe.test(template)) throw new Error("dist/index.html has no meta description tag");

const assets = readdirSync("dist/assets");

const escapeAttr = (value) =>
  String(value)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");

const jsonLdTag = (data) =>
  `<script type="application/ld+json">${JSON.stringify(data).replaceAll("<", "\\u003c")}</script>`;

const harnessApp = (description) => ({
  "@type": "SoftwareApplication",
  name: "Pled Harness",
  url: `${origin}/harness`,
  ...(description ? { description } : {}),
  applicationCategory: "DeveloperApplication",
  operatingSystem: "Linux, macOS, Windows",
  license: "https://www.gnu.org/licenses/agpl-3.0.html",
  isAccessibleForFree: true,
  offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
  downloadUrl: `${origin}/#install`,
  codeRepository: "https://github.com/tridtsatx/pled",
  image: `${origin}/shots/desktop-session.webp`,
  ...(description ? { screenshot: `${origin}/shots/desktop-session.webp` } : {}),
});

const breadcrumbList = (label, url) => ({
  "@type": "BreadcrumbList",
  itemListElement: [
    { "@type": "ListItem", position: 1, name: "Pled", item: `${origin}/` },
    { "@type": "ListItem", position: 2, name: label, item: url },
  ],
});

const buildJsonLd = (path, page, url) => {
  if (path === "/") {
    return {
      "@context": "https://schema.org",
      "@graph": [
        {
          "@type": "WebSite",
          name: "Pled",
          url: `${origin}/`,
          description: page.description,
        },
        harnessApp(),
      ],
    };
  }
  if (path === "/harness") {
    return {
      "@context": "https://schema.org",
      "@graph": [harnessApp(page.description), breadcrumbList(page.breadcrumb, url)],
    };
  }
  if (path === "/ide") {
    return {
      "@context": "https://schema.org",
      "@graph": [
        {
          "@type": "SoftwareApplication",
          name: "Pled IDE",
          url: `${origin}/ide`,
          description: page.description,
          applicationCategory: "DeveloperApplication",
          operatingSystem: "Linux",
          license: "https://www.gnu.org/licenses/agpl-3.0.html",
          isAccessibleForFree: true,
          offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
          codeRepository: "https://github.com/tridtsatx/pled-ide",
        },
        breadcrumbList(page.breadcrumb, url),
      ],
    };
  }
  return {
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": "TechArticle",
        headline: page.title,
        description: page.description,
        url,
        mainEntityOfPage: url,
        inLanguage: "en",
        publisher: {
          "@type": "Organization",
          name: "Pled",
          url: `${origin}/`,
          logo: {
            "@type": "ImageObject",
            url: `${origin}/icon-512.png`,
          },
        },
      },
      breadcrumbList(page.breadcrumb, url),
    ],
  };
};

const gz = (path) => writeFileSync(`${path}.gz`, gzipSync(readFileSync(path), { level: constants.Z_BEST_COMPRESSION }));
for (const [path, page] of Object.entries(PAGES)) {
  const url = `${origin}${path}`;
  const headTags = [
    `<link rel="canonical" href="${escapeAttr(url)}" />`,
    ...(path === "/" && gscVerification
      ? [`<meta name="google-site-verification" content="${escapeAttr(gscVerification)}" />`]
      : []),
    `<meta property="og:site_name" content="Pled" />`,
    `<meta property="og:type" content="${escapeAttr(page.ogType)}" />`,
    `<meta property="og:title" content="${escapeAttr(page.title)}" />`,
    `<meta property="og:description" content="${escapeAttr(page.description)}" />`,
    `<meta property="og:url" content="${escapeAttr(url)}" />`,
    `<meta property="og:image" content="${escapeAttr(ogImage)}" />`,
    `<meta property="og:image:width" content="1200" />`,
    `<meta property="og:image:height" content="630" />`,
    `<meta property="og:image:alt" content="${escapeAttr(ogImageAlt)}" />`,
    `<meta property="og:locale" content="en_US" />`,
    `<meta name="twitter:card" content="summary_large_image" />`,
    `<meta name="twitter:title" content="${escapeAttr(page.title)}" />`,
    `<meta name="twitter:description" content="${escapeAttr(page.description)}" />`,
    `<meta name="twitter:image" content="${escapeAttr(ogImage)}" />`,
    `<meta name="twitter:image:alt" content="${escapeAttr(ogImageAlt)}" />`,
    jsonLdTag(buildJsonLd(path, page, url)),
  ].join("\n    ");

  const html = template
    .replace(titleRe, () => `<title>${escapeAttr(page.title)}</title>`)
    .replace(descRe, () => `<meta name="description" content="${escapeAttr(page.description)}" />`)
    .replace("<!--head-->", () => headTags)
    .replace("<!--app-->", () => render(path));
  const dir = path === "/" ? "dist" : `dist${path}`;
  mkdirSync(dir, { recursive: true });
  writeFileSync(`${dir}/index.html`, html);
  gz(`${dir}/index.html`);
  console.log(`${path}: ${html.length} bytes`);
}

const sitemapUrls = Object.keys(PAGES)
  .map((path) => `  <url><loc>${escapeAttr(`${origin}${path}`)}</loc></url>`)
  .join("\n");
const sitemap = `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${sitemapUrls}\n</urlset>\n`;
writeFileSync("dist/sitemap.xml", sitemap);
gz("dist/sitemap.xml");
console.log(`/sitemap.xml: ${sitemap.length} bytes`);

const robots = [
  "User-agent: *",
  "Allow: /",
  "Disallow: /download/",
  "Disallow: /downloads.json",
  "Disallow: /v1/",
  "Disallow: /install.sh",
  "Disallow: /install.ps1",
  "Disallow: /healthz",
  "",
  `Sitemap: ${origin}/sitemap.xml`,
  "",
].join("\n");
writeFileSync("dist/robots.txt", robots);
gz("dist/robots.txt");
console.log(`/robots.txt: ${robots.length} bytes`);

const llmsPages = Object.entries(PAGES)
  .map(([path, page]) => {
    const label = path === "/" ? "Home" : page.breadcrumb;
    return `- [${label}](${origin}${path}): ${page.description}`;
  })
  .join("\n");
const llms = [
  "# Pled",
  "",
  "> Free, open-source (AGPL-3.0-or-later) coding agent written in Rust in two editions: Pled Harness (standalone desktop app, headless CLI and background daemon) and Pled IDE (native GPU-rendered editor with the agent built in). Bring your own keys or use free models; no account and no paid tier.",
  "",
  "## Pages",
  "",
  llmsPages,
  "",
  "## Install",
  "",
  `- Linux and macOS: \`curl -fsSL ${origin} | sh\``,
  `- Windows (PowerShell): \`irm ${origin} | iex\``,
  "",
  "## Source",
  "",
  "- [Pled Harness](https://github.com/tridtsatx/pled)",
  "- [Pled IDE](https://github.com/tridtsatx/pled-ide)",
  "- [pgpui](https://github.com/tridtsatx/pgpui)",
  "",
].join("\n");
writeFileSync("dist/llms.txt", llms);
gz("dist/llms.txt");
console.log(`/llms.txt: ${llms.length} bytes`);

gz("dist/site.webmanifest");
gz("dist/pled.svg");
for (const name of assets) if (/\.(js|css|svg)$/.test(name)) gz(`dist/assets/${name}`);
