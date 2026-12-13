//! What a run hands back: a priors entry (paste it into `cache_priors.toml`) and a summary
//! a person reads. Neither holds prompt text, headers or credentials.

use std::fmt::Write;

use pled_harness_provider::cache_priors::{
    CachePriors, Channel, InternalQuality, PriorEntry, PriorsError, QualityEntry, QualityPoint,
    quality_toml, to_toml,
};

use crate::measure::{CacheRun, MidEdit};
use crate::run::Report;

#[cfg(test)]
#[path = "report_tests.rs"]
mod report_tests;

impl Report {
    /// The measured profile as a priors row for `provider`/`model`: what the run did not
    /// measure is listed under `unknown` and left out of the profile fields it stands for.
    pub fn entry(&self, provider: &str, model: &str) -> PriorEntry {
        let c = &self.calibrated;
        let mut entry = PriorEntry::from_profile(
            provider,
            model,
            "pled calibrate",
            &self.options.today,
            &c.profile,
        );
        entry.unknown = c.unknown.clone();
        if entry.channel == Some(Channel::Unknown)
            && entry.quality_threshold_tokens.take().is_some()
        {
            entry.quality_source = None;
            entry.unknown.push("quality_threshold_tokens".into());
        }
        let blank = |name: &str| c.unknown.iter().any(|u| u == name);
        if blank("ttl_secs") {
            entry.ttl_secs = None;
        }
        if blank("p_hit") {
            entry.p_hit = None;
        }
        if blank("granularity") {
            entry.granularity = None;
        }
        if blank("min_cacheable_tokens") {
            entry.min_cacheable_tokens = None;
        }
        if blank("mid_edit") {
            entry.mid_edit = None;
        }
        entry.ttl_long_secs = None;
        entry.notes = Some(c.findings.join("; ")).filter(|n| !n.is_empty());
        entry
    }

    /// The priors file text of [`Report::entry`].
    pub fn profile_toml(&self, provider: &str, model: &str) -> Result<String, PriorsError> {
        let mut text = to_toml(&[self.entry(provider, model)])?;
        let channel = Channel::for_provider(provider);
        if let Some(run) = &self.measured.quality
            && channel != Channel::Unknown
        {
            let route = format!("{provider}/{model}");
            let points: Vec<_> = run
                .curve()
                .into_iter()
                .filter(|f| f.counted > 0)
                .map(|f| QualityPoint {
                    fill_percent: (100.0 * f.fill).round() as u8,
                    tokens: Some(f.tokens),
                    passed: f.passed,
                    counted: f.counted,
                })
                .collect();
            let internal = if points.is_empty() {
                InternalQuality::Unknown
            } else {
                InternalQuality::Observed {
                    source: format!(
                        "pled calibrate; seed {}; bar {}",
                        run.run_seed, run.pass_bar
                    ),
                    measured_at: self.options.today.clone(),
                    window_tokens: run.window_tokens,
                    points,
                }
            };
            let external = CachePriors::builtin()
                .quality(&route, channel)
                .map(|q| q.external.clone())
                .unwrap_or_default();
            let row = QualityEntry {
                channel,
                pending_id: false,
                internal,
                external,
            };
            text.push_str(&quality_toml(&[(route, row)].into())?);
        }
        Ok(text)
    }

    pub fn summary(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "pled calibrate {} ({})", self.label, self.options.today);
        let p = &self.calibrated.profile;
        let _ = writeln!(s, "\nProfile");
        for (field, value) in [
            ("ttl_secs", format!("{:?}", p.ttl_secs)),
            ("granularity", format!("{:?}", p.granularity)),
            ("p_hit", format!("{:.2}", p.p_hit)),
            (
                "rewrite_tokens_per_s",
                format!("{:?}", p.rewrite_tokens_per_s),
            ),
            ("min_cacheable_tokens", p.min_cacheable_tokens.to_string()),
            ("mid_edit", format!("{:?}", p.mid_edit)),
            (
                "quality_threshold_tokens",
                format!("{:?}", p.quality_threshold_tokens),
            ),
        ] {
            if !self.calibrated.unknown.iter().any(|f| f == field) {
                let _ = writeln!(s, "  {field:<25} {value}");
            }
        }
        if !self.calibrated.findings.is_empty() {
            let _ = writeln!(s, "\nFindings");
            for f in &self.calibrated.findings {
                let _ = writeln!(s, "  - {f}");
            }
        }
        if !self.calibrated.unknown.is_empty() {
            let _ = writeln!(s, "\nNot measured: {}", self.calibrated.unknown.join(", "));
        }
        if let Some(cache) = &self.measured.cache {
            cache_tables(&mut s, cache);
        }
        if !self.measured.ttl.is_empty() {
            let _ = writeln!(s, "\nTTL probes (gap: read of cached)");
            let mut probes = self.measured.ttl.clone();
            probes.sort_by_key(|p| p.gap_secs);
            for p in probes {
                let _ = writeln!(s, "  {:>5}s: {}/{}", p.gap_secs, p.hit.read, p.hit.expected);
            }
        }
        if let Some(MidEdit::NoReasoning) = &self.measured.mid_edit {
            let _ = writeln!(s, "\nMid edit: the model returned no reasoning to keep");
        }
        if let Some(q) = &self.measured.quality {
            let _ = writeln!(
                s,
                "\nQuality (window {} tokens, bar {:.0}%)",
                q.window_tokens,
                q.pass_bar * 100.0
            );
            for r in q.curve() {
                let _ = writeln!(
                    s,
                    "  {:>3.0}% {:>8} tokens: {}/{}",
                    r.fill * 100.0,
                    r.tokens,
                    r.passed,
                    r.counted
                );
            }
        }
        if !self.measured.errors.is_empty() {
            let _ = writeln!(s, "\nErrors");
            for e in &self.measured.errors {
                let _ = writeln!(s, "  - {e}");
            }
        }
        s
    }
}

fn cache_tables(s: &mut String, cache: &CacheRun) {
    let _ = writeln!(
        s,
        "\nCache scenarios (base {} tokens, {:.2} chars/token, empty dialog {} tokens)",
        cache.base_tokens, cache.chars_per_token, cache.overhead_tokens
    );
    for (name, hits) in [("repeat", &cache.repeats), ("append", &cache.appends)] {
        let cells: Vec<String> = hits
            .iter()
            .map(|h| format!("{}/{}", h.read, h.expected))
            .collect();
        if !cells.is_empty() {
            let _ = writeln!(s, "  {name}: read/prefix  {}", cells.join("  "));
        }
    }
    if !cache.cuts.is_empty() {
        let _ = writeln!(s, "  cuts (position in tokens, read, lost):");
        for c in &cache.cuts {
            let _ = writeln!(
                s,
                "    {:<18} kept {:>7}  read {:>7}  lost {:>7}",
                c.label,
                c.kept,
                c.read,
                c.kept.saturating_sub(c.read)
            );
        }
    }
    if !cache.latency.is_empty() {
        let cells: Vec<String> = cache
            .latency
            .iter()
            .map(|l| format!("{}tok {}ms", l.uncached, l.ttft_ms))
            .collect();
        let _ = writeln!(s, "  cold first token: {}", cells.join("  "));
    }
    if !cache.min_probes.is_empty() {
        let cells: Vec<String> = cache
            .min_probes
            .iter()
            .map(|m| format!("{}tok->{}", m.tokens, m.read))
            .collect();
        let _ = writeln!(
            s,
            "  minimum cacheable (size -> read by the second request): {}",
            cells.join("  ")
        );
    }
    for skipped in &cache.skipped {
        let _ = writeln!(s, "  skipped: {skipped}");
    }
}
