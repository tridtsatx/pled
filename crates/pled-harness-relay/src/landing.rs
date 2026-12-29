//! The landing page: one static document embedded in the binary. No scripts, no external
//! requests; the CSP says so and the browser enforces it.

use axum::http::StatusCode;
use axum::response::Response;

use crate::download::{Downloads, Entry};
use crate::product::Product;
use crate::site;

const PAGE: &str = include_str!("landing.html");

const CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; \
                   form-action 'none'; frame-ancestors 'none'";

/// The builds the Download section lists, by fixed name: a missing file shows as unavailable
/// instead of the page guessing what the directory holds. (name suffix, explanation)
const BUILDS: [(&str, &str); 5] = [
    ("x86_64-linux-v4", "Linux x86-64-v4: AVX-512 CPUs, fastest"),
    (
        "x86_64-linux-v3",
        "Linux x86-64-v3: most CPUs since ~2015 (AVX2)",
    ),
    (
        "x86_64-linux-musl",
        "Linux, static, no dependencies: Alpine and any Linux; headless CLI + daemon, no desktop GUI",
    ),
    (
        "x86_64-windows-v3.exe",
        "Windows x86-64 with AVX2 (most CPUs since ~2015)",
    ),
    (
        "x86_64-windows-v2.exe",
        "Windows x86-64, the baseline build",
    ),
];

fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

/// Pled Setup, the Windows installer, listed first among the downloads with its own title:
/// `pled-harness-<version>-<suffix>`. It picks the v3 or v2 build for the CPU itself.
const WINDOWS_SETUP: (&str, &str) = (
    "x86_64-windows-setup.exe",
    "Pled Setup for Windows: picks the build for your CPU, adds a Start-menu shortcut, uninstalls from Installed apps; no admin",
);

/// The self-host relay build, listed apart from the client builds: `pled-relay-<version>-<suffix>`.
const RELAY_BUILD: (&str, &str) = (
    "x86_64-linux-musl",
    "Relay server (self-host): static, no dependencies",
);

/// One download card. `title` is shown above the file name when it differs from it.
fn card(files: &[Entry], name: &str, title: Option<&str>, what: &str) -> String {
    let body = match files.iter().find(|e| e.name == name) {
        Some(e) => {
            let link = if files.iter().any(|s| s.name == format!("{name}.sha256")) {
                format!(" &middot; <a href=\"/download/{name}.sha256\">sha256</a>")
            } else {
                String::new()
            };
            let hash = e.sha256.as_deref().map_or(String::new(), |h| {
                format!("<span class=\"hash\">{h}</span>")
            });
            format!(
                "<span class=\"meta\"><a href=\"/download/{name}\">Download</a> &middot; {}{link}</span>{hash}",
                mib(e.size)
            )
        }
        None => "<span class=\"meta\">Not available yet.</span>".to_owned(),
    };
    let head = title.map_or(format!("<h3>{name}</h3>"), |t| {
        format!("<h3>{t}</h3><p class=\"fname\">{name}</p>")
    });
    format!("<div class=\"card\">{head}<p>{what}</p>{body}</div>\n")
}

/// The Download section, rendered on the server so the page stays script-free. Every
/// interpolated string is a constant, a validated file name or a validated hex digest.
async fn downloads_section(dl: &Downloads) -> String {
    let files = dl.listing(Product::Harness).await.unwrap_or_default();
    let version = env!("CARGO_PKG_VERSION");
    let mut cards = String::new();
    let mut first = String::new();
    for (suffix, what) in BUILDS {
        let base = format!("pled-harness-{version}-{suffix}");
        let name = if let Some(stem) = suffix.strip_suffix(".exe") {
            let bundle = format!("pled-harness-{version}-{stem}.zip");
            if files.iter().any(|e| e.name == bundle) {
                bundle
            } else {
                base
            }
        } else {
            let bundle = format!("{base}.tar.gz");
            if files.iter().any(|e| e.name == bundle) {
                bundle
            } else {
                base
            }
        };
        if first.is_empty() {
            first = name.clone();
        }
        cards.push_str(&card(&files, &name, None, what));
    }
    let (suffix, what) = WINDOWS_SETUP;
    let setup = card(
        &files,
        &format!("pled-harness-{version}-{suffix}"),
        Some("Windows installer"),
        what,
    );
    let (suffix, what) = RELAY_BUILD;
    let relay = card(
        &files,
        &format!("pled-relay-{version}-{suffix}"),
        Some("Relay server (self-host)"),
        what,
    );
    let manual = if first.ends_with(".tar.gz") {
        format!("tar -xzf {first} &amp;&amp; ./pled --version")
    } else {
        format!("chmod +x {first} &amp;&amp; ./{first} --version")
    };
    format!(
        "<section id=\"download\" class=\"dl\" aria-labelledby=\"download-h\">\n<h2 id=\"download-h\">Download</h2>\n<div class=\"grid\">\n{setup}{cards}{relay}</div>\n<h3>Install</h3>\n<pre><code>curl -fsSL https://pled.sh | sh</code></pre>\n<p class=\"dim\">It picks the build for your CPU and libc, checks the sha256, installs to ~/.local/bin (root: /usr/local/bin) and adds a launcher entry for desktop builds. On Windows: <code>irm https://pled.sh | iex</code></p>\n<p>Or by hand:</p>\n<pre><code>{manual}</code></pre>\n<p class=\"dim\">Pick the first build your CPU runs. The static Linux build is headless only. Check the file against its sha256. The relay server is for <a href=\"#self\">running your own relay</a>; you do not need it to use pled.</p>\n</section>\n"
    )
}

pub async fn page(downloads: Option<&Downloads>) -> Response {
    let (nav, section, cache) = match downloads {
        Some(dl) => (
            "<a href=\"#download\">Download</a>",
            downloads_section(dl).await,
            "public, max-age=300",
        ),
        None => ("", String::new(), "public, max-age=3600"),
    };
    let html = PAGE
        .replace("<!--downloads-nav-->", nav)
        .replace("<!--downloads-->", &section)
        .replace(
            "<!--relay-dl-->",
            if downloads.is_some() {
                "the <a href=\"#download\">static binary from this site</a> (check its sha256)"
            } else {
                "the static musl binary from a release"
            },
        );
    site::html(StatusCode::OK, CSP, cache, site::fill(&html))
}
