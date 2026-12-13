//! What a config load ignored or changed, by dotted key: unknown keys (typos —
//! serde drops them silently), keys that do nothing, deprecated keys, and values
//! repaired into range. The load itself never fails on any of these; the report
//! is what makes them visible (the TUI shows it as a notice on attach, the load
//! logs it).

use pled_harness_i18n::t;

use crate::registry::{self, ValidationError};

#[cfg(test)]
#[path = "check_tests.rs"]
mod check_tests;

/// Cap on the issues one report keeps: a file pasted into the wrong place can
/// carry hundreds of unknown keys, and a notice does not need them all.
pub const MAX_CONFIG_ISSUES: usize = 32;

/// Longest key a report repeats; a longer one is cut (the file is user input).
const MAX_KEY_CHARS: usize = 96;

/// Edits a typo may be away from the key it meant and still be suggested.
const SUGGEST_MAX_DISTANCE: usize = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct ConfigIssue {
    /// Dotted key path, e.g. `ui.vimm`.
    pub key: String,
    pub kind: ConfigIssueKind,
}

/// Keep the evidence, not translated text: loading precedes language selection.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfigIssueKind {
    Unknown {
        suggestion: Option<&'static str>,
    },
    UnknownProviderDialect,
    DeprecatedAgent,
    ProviderCeilingSet,
    ProviderCeilingMigrated {
        ceiling: i64,
    },
    ThinkingOverridden,
    ThinkingRenamed,
    DeadLimit,
    Repaired {
        reason: ValidationError,
        chosen: toml::Value,
    },
}

impl std::fmt::Display for ConfigIssueKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&match self {
            Self::Unknown {
                suggestion: Some(key),
            } => t!("config-unknown-suggestion", key = *key),
            Self::Unknown { suggestion: None } => t!("config-unknown"),
            Self::UnknownProviderDialect => t!("config-unknown-provider-dialect"),
            Self::DeprecatedAgent => t!("config-agent-deprecated"),
            Self::ProviderCeilingSet => t!("config-ceiling-set"),
            Self::ProviderCeilingMigrated { ceiling } => {
                t!("config-ceiling-migrated", ceiling = ceiling.to_string())
            }
            Self::ThinkingOverridden => t!("config-thinking-overridden"),
            Self::ThinkingRenamed => t!("config-thinking-renamed"),
            Self::DeadLimit => t!("config-dead-limit"),
            Self::Repaired { reason, chosen } => t!(
                "config-repaired",
                reason = reason.to_string(),
                chosen = chosen.to_string()
            ),
        })
    }
}

impl std::fmt::Display for ConfigIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.key, self.kind)
    }
}

/// Issues of one load, in the order they were found, at most
/// [`MAX_CONFIG_ISSUES`]; `dropped` counts the rest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConfigReport {
    pub issues: Vec<ConfigIssue>,
    pub dropped: usize,
}

impl ConfigReport {
    pub fn is_empty(&self) -> bool {
        self.issues.is_empty() && self.dropped == 0
    }

    /// Issue count including the dropped ones.
    pub fn len(&self) -> usize {
        self.issues.len() + self.dropped
    }

    pub(crate) fn push(&mut self, key: &str, kind: ConfigIssueKind) {
        if self.issues.len() >= MAX_CONFIG_ISSUES {
            self.dropped += 1;
            return;
        }
        let key = if key.chars().count() > MAX_KEY_CHARS {
            let mut cut: String = key.chars().take(MAX_KEY_CHARS).collect();
            cut.push('…');
            cut
        } else {
            key.to_string()
        };
        self.issues.push(ConfigIssue { key, kind });
    }

    fn has_key(&self, key: &str) -> bool {
        self.issues.iter().any(|issue| issue.key == key)
    }

    /// Drop the whole entry: defaulting an unknown dialect could send credentials
    /// or prompts over the wrong transport.
    pub(crate) fn skip_unknown_dialects(&mut self, table: &mut toml::Table) {
        let Some(providers) = table
            .get_mut("providers")
            .and_then(toml::Value::as_table_mut)
        else {
            return;
        };
        providers.retain(|id, entry| {
            if let Some(name) = entry.get("dialect").and_then(toml::Value::as_str)
                && pled_harness_types::ProviderDialect::parse(name).is_none()
            {
                self.push(
                    &format!("providers.{id}.dialect"),
                    ConfigIssueKind::UnknownProviderDialect,
                );
                return false;
            }
            true
        });
    }

    /// Record a key serde ignored, unless an earlier pass already explained
    /// it (a dead limit is ignored too, but for a known reason).
    pub(crate) fn push_unknown(&mut self, path: &serde_ignored::Path<'_>) {
        let key = dotted(path);
        if self.has_key(&key) {
            return;
        }
        self.push(
            &key,
            ConfigIssueKind::Unknown {
                suggestion: suggest(&key),
            },
        );
    }
}

/// `serde_ignored` spells an `Option`/newtype step as `?`; a config key has none.
fn dotted(path: &serde_ignored::Path<'_>) -> String {
    path.to_string()
        .split('.')
        .filter(|part| *part != "?")
        .collect::<Vec<_>>()
        .join(".")
}

/// The settings-registry key closest to `key`, when it is a typo away.
fn suggest(key: &str) -> Option<&'static str> {
    registry::all_settings()
        .iter()
        .map(|entry| (edit_distance(key, entry.dotted_key), entry.dotted_key))
        .filter(|(distance, _)| *distance <= SUGGEST_MAX_DISTANCE)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, known)| known)
}

/// Levenshtein distance over chars.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(ca != *cb))
                .min(above + 1)
                .min(row[j] + 1);
            diagonal = above;
        }
    }
    row[b.len()]
}
