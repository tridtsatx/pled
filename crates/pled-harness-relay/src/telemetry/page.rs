//! `/telemetry/{id}`: what is stored for one id, in the landing's look. Rendered on the server,
//! no script. Every value that came from a report goes through [`esc`].

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::store::Stored;

/// Rows shown in the list of reports and in the crash list (the JSON route has them all).
const MAX_ROWS: usize = 100;

pub(super) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// `2026-12-09 14:03 UTC` (civil-from-days, Howard Hinnant's algorithm).
pub(super) fn utc(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
}

fn pct(ok: u64, total: u64) -> String {
    if total == 0 {
        "-".to_owned()
    } else {
        format!("{:.1}%", ok as f64 * 100.0 / total as f64)
    }
}

fn period(r: &Stored) -> String {
    format!(
        "{} to {}",
        utc(r.report.period_start),
        utc(r.report.period_end)
    )
}

/// How a counted table ends: the share of successes, or of failures.
#[derive(Clone, Copy)]
enum Share {
    Succeeded,
    Failed,
}

/// A counted table: `rows` are `(label cells, count, failed)`; `head` names the label cells and
/// the count column, then comes the share column.
fn counted(out: &mut String, head: &[&str], share: Share, rows: Vec<(Vec<String>, u64, u64)>) {
    if rows.is_empty() {
        out.push_str("<p class=\"dim\">None in these reports.</p>\n");
        return;
    }
    out.push_str("<div class=\"scroll\"><table>\n<thead><tr>");
    for h in head {
        let _ = write!(out, "<th scope=\"col\">{h}</th>");
    }
    let label = match share {
        Share::Succeeded => "Succeeded",
        Share::Failed => "Failed",
    };
    let _ = writeln!(
        out,
        "<th scope=\"col\" class=\"num\">{label}</th></tr></thead>\n<tbody>"
    );
    for (cells, n, failed) in rows {
        out.push_str("<tr>");
        for c in cells {
            let _ = write!(out, "<td>{}</td>", esc(&c));
        }
        let shown = match share {
            Share::Succeeded => n.saturating_sub(failed),
            Share::Failed => failed.min(n),
        };
        let _ = writeln!(
            out,
            "<td class=\"num\">{n}</td><td class=\"num\">{}</td></tr>",
            pct(shown, n)
        );
    }
    out.push_str("</tbody></table></div>\n");
}

/// The sums over all stored reports as HTML sections.
fn totals(reports: &[Stored]) -> String {
    let mut models: BTreeMap<(&str, &str), (u64, u64)> = BTreeMap::new();
    let mut tools: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    let mut errors: BTreeMap<&str, u64> = BTreeMap::new();
    let (mut bash_runs, mut bash_failed) = (0u64, 0u64);
    for r in reports.iter().map(|s| &s.report) {
        for m in &r.models {
            let e = models.entry((&m.provider, &m.model)).or_default();
            e.0 += u64::from(m.turns);
            e.1 += u64::from(m.failed_turns);
        }
        for t in &r.tools {
            let e = tools.entry(&t.tool).or_default();
            e.0 += u64::from(t.calls);
            e.1 += u64::from(t.failed);
        }
        for e in &r.errors {
            *errors.entry(&e.kind).or_default() += u64::from(e.count);
        }
        bash_runs += u64::from(r.bash.runs);
        bash_failed += u64::from(r.bash.failed);
    }
    let mut out = String::new();
    out.push_str("<section aria-labelledby=\"models-h\"><h2 id=\"models-h\">Models</h2>\n");
    let rows = models
        .into_iter()
        .map(|((p, m), (n, f))| (vec![p.to_owned(), m.to_owned()], n, f))
        .collect();
    counted(
        &mut out,
        &["Provider", "Model", "Turns"],
        Share::Failed,
        rows,
    );
    out.push_str(
        "</section>\n<section aria-labelledby=\"tools-h\"><h2 id=\"tools-h\">Tools</h2>\n",
    );
    let rows = tools
        .into_iter()
        .map(|(t, (n, f))| (vec![t.to_owned()], n, f))
        .collect();
    counted(&mut out, &["Tool", "Calls"], Share::Succeeded, rows);
    out.push_str(
        "</section>\n<section aria-labelledby=\"bash-h\"><h2 id=\"bash-h\">Shell commands</h2>\n",
    );
    let rows = if bash_runs == 0 {
        Vec::new()
    } else {
        vec![(vec!["bash".to_owned()], bash_runs, bash_failed)]
    };
    counted(&mut out, &["Tool", "Runs"], Share::Succeeded, rows);
    out.push_str(
        "</section>\n<section aria-labelledby=\"errors-h\"><h2 id=\"errors-h\">Error kinds</h2>\n",
    );
    if errors.is_empty() {
        out.push_str("<p class=\"dim\">None in these reports.</p>\n");
    } else {
        out.push_str("<div class=\"scroll\"><table>\n<thead><tr><th scope=\"col\">Kind</th><th scope=\"col\" class=\"num\">Count</th></tr></thead>\n<tbody>\n");
        for (k, n) in errors {
            let _ = writeln!(
                out,
                "<tr><td>{}</td><td class=\"num\">{n}</td></tr>",
                esc(k)
            );
        }
        out.push_str("</tbody></table></div>\n");
    }
    out.push_str("</section>\n");
    out
}

fn crashes(reports: &[Stored]) -> String {
    let mut all: Vec<_> = reports.iter().flat_map(|s| &s.report.crashes).collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.at));
    let mut out =
        String::from("<section aria-labelledby=\"crashes-h\"><h2 id=\"crashes-h\">Crashes</h2>\n");
    if all.is_empty() {
        out.push_str("<p class=\"dim\">None in these reports.</p>\n");
    } else {
        out.push_str("<div class=\"scroll\"><table>\n<thead><tr><th scope=\"col\">When</th><th scope=\"col\">Where</th><th scope=\"col\">Product</th><th scope=\"col\">Version</th></tr></thead>\n<tbody>\n");
        for c in all.iter().take(MAX_ROWS) {
            let _ = writeln!(
                out,
                "<tr><td>{}</td><td class=\"mono\">{}</td><td>{}</td></tr>",
                utc(c.at),
                esc(&c.location),
                esc(&c.version)
            );
        }
        out.push_str("</tbody></table></div>\n");
    }
    out.push_str("</section>\n");
    out
}

/// The system facts of the newest report.
fn system(latest: &Stored) -> String {
    let r = &latest.report;
    let (a, s) = (&r.app, &r.system);
    let list = |v: &[String]| {
        if v.is_empty() {
            "none".to_owned()
        } else {
            v.join(", ")
        }
    };
    let libc = match &s.libc_version {
        Some(v) => format!("{} {v}", s.libc),
        None => s.libc.clone(),
    };
    let rows = [
        ("Product", latest.product.label().to_owned()),
        (
            "Pled Harness",
            format!("{} ({}, {})", a.version, a.commit, a.variant),
        ),
        ("Frontends used", list(&a.frontends)),
        ("OS", s.os.clone()),
        ("Kernel", s.kernel.clone()),
        (
            "Distribution",
            s.distro.clone().unwrap_or_else(|| "unknown".to_owned()),
        ),
        ("C library", libc),
        ("Display", s.display.clone()),
        ("CPU level", s.cpu_level.clone()),
        ("CPU features", list(&s.cpu_features)),
        ("Cores", s.cores.to_string()),
        ("RAM", format!("{} GiB", s.ram_gib)),
    ];
    let mut out = String::from(
        "<section aria-labelledby=\"system-h\"><h2 id=\"system-h\">System</h2>\n<p class=\"dim\">From the newest report.</p>\n<table>\n<tbody>\n",
    );
    for (k, v) in rows {
        let _ = writeln!(
            out,
            "<tr><th scope=\"row\">{k}</th><td>{}</td></tr>",
            esc(&v)
        );
    }
    out.push_str("</tbody></table>\n</section>\n");
    out
}

fn list(reports: &[Stored]) -> String {
    let mut out = String::from(
        "<section aria-labelledby=\"list-h\"><h2 id=\"list-h\">Reports</h2>\n<div class=\"scroll\"><table>\n<thead><tr><th scope=\"col\">Received</th><th scope=\"col\">Period</th><th scope=\"col\">Version</th></tr></thead>\n<tbody>\n",
    );
    for r in reports.iter().rev().take(MAX_ROWS) {
        let _ = writeln!(
            out,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            utc(r.received),
            period(r),
            r.product.label(),
            esc(&r.report.app.version)
        );
    }
    out.push_str("</tbody></table></div>\n");
    if reports.len() > MAX_ROWS {
        let _ = writeln!(
            out,
            "<p class=\"dim\">{} older reports are not listed here.</p>",
            reports.len() - MAX_ROWS
        );
    }
    out.push_str("</section>\n");
    out
}

/// The whole page for a valid id. `reports` oldest first; empty means nothing is stored.
pub(super) fn render(id: &str, reports: &[Stored], deleted: bool) -> String {
    let mut body = String::new();
    body.push_str("<div class=\"page\">\n<h1>Your Pled Harness telemetry</h1>\n");
    let _ = writeln!(
        body,
        "<p>This is everything the relay stores for the random id <code>{id}</code>: the anonymous usage reports a Pled Harness with telemetry turned on sent. The id is the only key; anyone who knows it can read and delete these reports, and nobody else can. The relay stores no IP address with them. <a href=\"https://pled.sh/telemetry\">What is collected, and what never is</a>.</p>"
    );
    if deleted {
        body.push_str("<p class=\"free\"><strong>Deleted.</strong> Everything stored for this id is gone.</p>\n");
    }
    match reports.last() {
        None => body.push_str("<p class=\"note\">Nothing is stored for this id.</p>\n"),
        Some(latest) => {
            let _ = writeln!(
                body,
                "<p class=\"dim\">{} reports, newest received {}. Reports older than 180 days are removed automatically.</p>",
                reports.len(),
                utc(latest.received)
            );
            body.push_str("</div>\n");
            body.push_str(&totals(reports));
            body.push_str(&crashes(reports));
            body.push_str(&system(latest));
            body.push_str(&list(reports));
            let _ = writeln!(
                body,
                "<section aria-labelledby=\"delete-h\"><h2 id=\"delete-h\">Delete</h2>\n<p>Removes every report stored for this id, at once and for good. Telemetry stays on in your Pled Harness until you turn it off there; the next report would start a new history under the same id, or switch to a new id in Pled Harness's settings.</p>\n<form method=\"post\" action=\"/telemetry/{id}/delete\"><button class=\"danger\" type=\"submit\">Delete all data for this id</button></form>\n</section>"
            );
            return shell(&body);
        }
    }
    body.push_str("</div>\n");
    shell(&body)
}

/// The page for an id that is not even well-formed.
pub(super) fn render_bad_id() -> String {
    shell(
        "<div class=\"page\">\n<h1>Your Pled Harness telemetry</h1>\n<p class=\"note\">Nothing is stored for this address. A telemetry id is 64 lowercase hex digits; Pled Harness shows your personal link in its settings.</p>\n</div>\n",
    )
}

fn shell(body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"color-scheme\" content=\"dark light\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<meta name=\"robots\" content=\"noindex\">\n<title>Pled Harness telemetry</title>\n<!--icon-->\n<style>\n<!--css--></style>\n</head>\n<body>\n<header>\n<div class=\"wrap\">\n<a class=\"brand\" href=\"/\" aria-label=\"Pled Harness\"><!--brand--></a>\n<nav aria-label=\"Sections\"><a href=\"https://pled.sh/telemetry\">About telemetry</a></nav>\n</div>\n</header>\n<main>\n<div class=\"wrap\">\n{body}</div>\n</main>\n<footer>\n<div class=\"wrap\">\n<p>Pled Harness &middot; AGPL-3.0 &middot; <a href=\"https://github.com/tridtsatx/pled\">source on GitHub</a></p>\n<p>No cookies, no scripts, no analytics, no external requests.</p>\n</div>\n</footer>\n</body>\n</html>\n"
    )
}
