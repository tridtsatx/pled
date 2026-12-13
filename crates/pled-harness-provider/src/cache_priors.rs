//! Built-in priors of what a route's prompt cache does: a TOML table (`data/cache_priors.toml`)
//! keyed by provider and model-id globs, each entry with where its numbers come from. It is the
//! starting point of `Session::cache_profile`; real traffic then corrects it
//! ([`pled_harness_types::cache_evidence`]), and `pled calibrate` produces new entries in this
//! very format. Spec `2026-12-11-context-economy-design.md` §6.
//!
//! A number that nobody measured or documented is not in the table: the entry lists it under
//! `unknown` and the profile keeps [`CacheProfile::default`] for it.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use pled_harness_types::{CacheGranularity, CacheProfile, MidEditLoss};
use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "cache_priors_tests.rs"]
mod cache_priors_tests;

const DATA: &str = include_str!("../data/cache_priors.toml");

fn any() -> String {
    "*".to_string()
}

/// The provider id identifies the deployment; a plan key is not a metered API key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    ApiKey,
    Subscription,
    Cli,
    Unknown,
}

impl Channel {
    pub fn for_provider(id: &str) -> Self {
        if crate::registry_transports::is_transport_id(id) {
            Self::Cli
        } else if id == "devin" || crate::reference::plan::plan_of(id, None).is_some() {
            Self::Subscription
        } else if crate::find_builtin(id).is_some_and(|p| p.api_key_env.is_some()) {
            Self::ApiKey
        } else {
            Self::Unknown
        }
    }
}

/// Public scores are observations, never a compaction threshold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalQuality {
    pub source: String,
    pub measured_at: String,
    pub min_tokens: u32,
    pub max_tokens: u32,
    pub accuracy: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityPoint {
    pub fill_percent: u8,
    /// Mean prompt size, absent when only a fill fraction was recorded.
    pub tokens: Option<u64>,
    pub passed: u32,
    pub counted: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum InternalQuality {
    Unknown,
    Observed {
        source: String,
        measured_at: String,
        window_tokens: u32,
        points: Vec<QualityPoint>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityEntry {
    pub channel: Channel,
    /// A named slot in the spec whose exact deployment model id is not known yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending_id: bool,
    pub internal: InternalQuality,
    /// Empty explicitly means no matching public evidence.
    pub external: Vec<ExternalQuality>,
}

fn provenance(source: &str, date: &str) -> bool {
    !source.trim().is_empty() && date.len() == 10 && date.parse::<chrono::NaiveDate>().is_ok()
}

impl QualityEntry {
    fn valid(&self, route: &str) -> bool {
        let Some((provider, model)) = route.split_once('/') else {
            return false;
        };
        if model.trim().is_empty()
            || route.contains('*')
            || self.channel == Channel::Unknown
            || self.channel != Channel::for_provider(provider)
        {
            return false;
        }
        if self.pending_id {
            return self.external.is_empty() && self.internal == InternalQuality::Unknown;
        }
        if let InternalQuality::Observed {
            source,
            measured_at,
            window_tokens,
            points,
        } = &self.internal
            && (!provenance(source, measured_at)
                || *window_tokens == 0
                || points.is_empty()
                || points
                    .windows(2)
                    .any(|p| p[0].fill_percent >= p[1].fill_percent)
                || points.iter().any(|p| {
                    !(1..=100).contains(&p.fill_percent)
                        || p.tokens == Some(0)
                        || p.counted == 0
                        || p.passed > p.counted
                }))
        {
            return false;
        }
        self.external.iter().enumerate().all(|(i, e)| {
            provenance(&e.source, &e.measured_at)
                && e.min_tokens > 0
                && e.min_tokens <= e.max_tokens
                && (0.0..=1.0).contains(&e.accuracy)
                && !self.external[..i]
                    .iter()
                    .any(|other| other.key() == e.key())
        })
    }
}

impl ExternalQuality {
    pub fn key(&self) -> (&str, &str, u32, u32) {
        (
            &self.source,
            &self.measured_at,
            self.min_tokens,
            self.max_tokens,
        )
    }
}

/// One row of the table. The profile fields are all optional: an absent one is unknown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriorEntry {
    /// Provider id glob (`anthropic`, `*`); `*` matches every provider.
    #[serde(default = "any")]
    pub provider: String,
    /// Legacy cache-only rows can omit this. Unknown-channel archival rows never match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<Channel>,
    /// Model id glob (`claude-opus-5-*`), case-insensitive.
    pub model: String,
    /// Where the numbers come from: `pled calibrate`, a manual run, a vendor doc page.
    pub source: String,
    /// `YYYY-MM-DD` of the measurement or of the documentation check.
    pub measured_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Profile fields nobody has measured or found documented for this route.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_secs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_long_secs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub granularity: Option<CacheGranularity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p_hit: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewrite_tokens_per_s: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_cacheable_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mid_edit: Option<MidEditLoss>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_threshold_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_source: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum PriorsError {
    #[error("cache priors: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("cache priors: {0}")]
    Write(#[from] toml::ser::Error),
    #[error("invalid quality evidence or channel for {0}")]
    Invalid(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    entry: Vec<PriorEntry>,
    #[serde(default)]
    quality: BTreeMap<String, QualityEntry>,
}

#[derive(Serialize)]
struct FileOut<'a> {
    entry: &'a [PriorEntry],
}

impl PriorEntry {
    /// The profile this entry states: its fields over [`CacheProfile::default`].
    pub fn profile(&self) -> CacheProfile {
        self.over(CacheProfile::default())
    }

    /// The fields this entry states over `base` (what the provider documents, or the
    /// default); a field the entry leaves unknown keeps `base`'s value.
    pub fn over(&self, base: CacheProfile) -> CacheProfile {
        CacheProfile {
            ttl_secs: self.ttl_secs.or(base.ttl_secs),
            ttl_long_secs: self.ttl_long_secs.or(base.ttl_long_secs),
            granularity: self.granularity.unwrap_or(base.granularity),
            p_hit: self.p_hit.map_or(base.p_hit, |p| p as f32),
            cut_reuse: base.cut_reuse,
            rewrite_tokens_per_s: self.rewrite_tokens_per_s.or(base.rewrite_tokens_per_s),
            min_cacheable_tokens: self
                .min_cacheable_tokens
                .unwrap_or(base.min_cacheable_tokens),
            mid_edit: self.mid_edit.unwrap_or(base.mid_edit),
            quality_threshold_tokens: self
                .quality_threshold_tokens
                .or(base.quality_threshold_tokens),
            quality_source: self.quality_source.clone().or(base.quality_source),
        }
    }

    /// An entry stating every field of a measured `profile`.
    pub fn from_profile(
        provider: &str,
        model: &str,
        source: &str,
        measured_at: &str,
        profile: &CacheProfile,
    ) -> Self {
        Self {
            provider: provider.to_string(),
            channel: Some(Channel::for_provider(provider)),
            model: model.to_string(),
            source: source.to_string(),
            measured_at: measured_at.to_string(),
            notes: None,
            unknown: Vec::new(),
            ttl_secs: profile.ttl_secs,
            ttl_long_secs: profile.ttl_long_secs,
            granularity: Some(profile.granularity),
            p_hit: Some((f64::from(profile.p_hit) * 1000.0).round() / 1000.0),
            rewrite_tokens_per_s: profile.rewrite_tokens_per_s,
            min_cacheable_tokens: Some(profile.min_cacheable_tokens),
            mid_edit: Some(profile.mid_edit),
            quality_threshold_tokens: profile.quality_threshold_tokens,
            quality_source: profile.quality_source.clone(),
        }
    }

    fn matches(&self, provider: &str, model: &str) -> bool {
        if let Some(channel) = self.channel {
            if self.provider != provider || self.provider == "*" {
                return false;
            }
            return if self.quality_threshold_tokens.is_some() || channel == Channel::Unknown {
                self.model == model
            } else {
                glob_match(&self.model, model)
            };
        }
        glob_match(&self.provider, provider) && glob_match(&self.model, model)
    }
}

/// The table: entries in file order, the first match wins, so specific rows go first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CachePriors {
    entries: Vec<PriorEntry>,
    quality: BTreeMap<String, QualityEntry>,
}

impl CachePriors {
    pub fn parse(text: &str) -> Result<Self, PriorsError> {
        let file: File = toml::from_str(text)?;
        for e in &file.entry {
            let known = e.channel.is_some_and(|c| c != Channel::Unknown);
            if (known && e.channel != Some(Channel::for_provider(&e.provider)))
                || e.quality_threshold_tokens.is_some_and(|n| {
                    !known
                        || n == 0
                        || e.model.contains('*')
                        || e.model.trim().is_empty()
                        || !provenance(
                            e.quality_source.as_deref().unwrap_or_default(),
                            &e.measured_at,
                        )
                        || e.unknown.iter().any(|u| u == "quality_threshold_tokens")
                })
            {
                return Err(PriorsError::Invalid(format!("{}/{}", e.provider, e.model)));
            }
        }
        validate_quality(&file.quality)?;
        Ok(Self {
            entries: file.entry,
            quality: file.quality,
        })
    }

    /// The table shipped in the binary. A table that does not parse (a bug the unit test
    /// catches) leaves every route on [`CacheProfile::default`] rather than failing a session.
    pub fn builtin() -> &'static CachePriors {
        static TABLE: OnceLock<CachePriors> = OnceLock::new();
        TABLE.get_or_init(|| {
            Self::parse(DATA).unwrap_or_else(|err| {
                log::error!("{err}");
                Self::default()
            })
        })
    }

    pub fn quality_matrix(&self) -> &BTreeMap<String, QualityEntry> {
        &self.quality
    }

    /// No glob, family, snapshot or provider fallback for quality.
    pub fn quality(&self, route: &str, channel: Channel) -> Option<&QualityEntry> {
        self.quality
            .get(route)
            .filter(|row| !row.pending_id && row.channel == channel)
    }

    pub fn entries(&self) -> &[PriorEntry] {
        &self.entries
    }

    pub fn lookup(&self, provider: &str, model: &str) -> Option<&PriorEntry> {
        self.entries.iter().find(|e| e.matches(provider, model))
    }

    /// The prior profile of a route: its entry, or [`CacheProfile::default`].
    pub fn profile(&self, provider: &str, model: &str) -> CacheProfile {
        self.profile_over(provider, model, CacheProfile::default())
    }

    /// The prior profile of a route over `base`: its entry's known fields, the rest (and
    /// everything when no entry matches) from `base`.
    pub fn profile_over(&self, provider: &str, model: &str, base: CacheProfile) -> CacheProfile {
        match self.lookup(provider, model) {
            Some(entry) => entry.over(base),
            None => base,
        }
    }
}

fn validate_quality(quality: &BTreeMap<String, QualityEntry>) -> Result<(), PriorsError> {
    for (route, row) in quality {
        if !row.valid(route) {
            return Err(PriorsError::Invalid(route.clone()));
        }
    }
    Ok(())
}

/// A standalone replacement for the quality section, without cache rows.
pub fn quality_toml(quality: &BTreeMap<String, QualityEntry>) -> Result<String, PriorsError> {
    #[derive(Serialize)]
    struct Matrix<'a> {
        quality: &'a BTreeMap<String, QualityEntry>,
    }
    validate_quality(quality)?;
    Ok(toml::to_string(&Matrix { quality })?)
}

/// `entries` as a priors file (what `pled calibrate` writes and the table is made of).
pub fn to_toml(entries: &[PriorEntry]) -> Result<String, PriorsError> {
    Ok(toml::to_string(&FileOut { entry: entries })?)
}

/// Case-insensitive match of `text` against `pattern`, where `*` stands for any run of
/// characters (including none) and everything else for itself.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let (mut p, mut t) = (0, 0);
    // The last `*` seen and the text position it currently swallows up to.
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if p < pattern.len() && pattern[p] == text[t] {
            p += 1;
            t += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}
