//! Which reference-catalog entry a provider's model id names.
//!
//! A gateway re-spells the id the reference catalog lists a model under:
//! `anthropic/claude-opus-5.5`, `global.anthropic.claude-opus-5-5-v1:0`,
//! `[Kiro] claude-opus-5-5`, `claude-opus-5-5:free`, `gpt-4-0613`. Matching by
//! exact id leaves most of a gateway's list blank; matching by a loose identity
//! conflates `gpt-5.5` with `gpt-5.5-pro`. The middle road (omp's
//! `identity/metrics.ts`):
//!
//! 1. [`core`] drops pure decorations: reseller brackets, the vendor
//!    namespace, dotted region/vendor prefixes. [`key_of`] folds the rest onto
//!    the catalog's key space with [`canonical_model_id`] (`.`/`_` spelled `-`,
//!    lower case, snapshot dates gone); a `:tag` that only names a billing or
//!    routing variant (`:free`, Bedrock's `:0`) is dropped, one that names a
//!    size or a variant (`:397b`, `:thinking`) stays part of the key.
//! 2. [`resolve`] tries that key, then the key with trailing decorations
//!    removed one at a time (`-free`, `-fp8`, `-high`, a `-0613` snapshot tag,
//!    Bedrock's `-v1`). The first key the catalog lists wins — if its
//!    [`Identity`] agrees with the wire id's.
//!
//! Nothing strips a family or size word (`-pro`, `-mini`, `-max`, `-397b`), so
//! `gpt-5.5-pro` cannot land on `gpt-5.5` nor `qwen3-max` on `qwen3`; the
//! identity check is the second line behind that rule.

use pled_harness_types::canonical_model_id;

/// `:tag`s that name a billing or routing variant of the same model.
const NEUTRAL_TAGS: &[&str] = &[
    "free",
    "cloud",
    "beta",
    "nitro",
    "floor",
    "exacto",
    "online",
    "extended",
    "original",
    "optimized",
    "customtools",
    "contributor",
    "latest",
];

/// Trailing `-markers` that leave the model as it is: billing, routing,
/// quantization (omp's discovery vocabulary, less `search`, which names a
/// different product, and `max`, which is a family: `qwen3-max`).
const NEUTRAL_MARKERS: &[&str] = &[
    "free",
    "cloud",
    "nitro",
    "exacto",
    "original",
    "optimized",
    "customtools",
    "contributor",
    "latest",
    "wm",
    "nvfp4",
    "fp8",
    "fp4",
    "bf16",
    "int8",
    "int4",
];

/// Trailing markers that pin a reasoning effort onto the id (`o3-mini-high`).
const EFFORT_MARKERS: &[&str] = &["minimal", "low", "medium", "high", "xhigh", "none"];

/// A catalog entry [`resolve`] found, and how.
#[derive(Debug, PartialEq)]
pub struct Resolved<'a, T> {
    pub entry: &'a T,
    /// The key it is listed under.
    pub key: String,
    /// Found under the id's own key, nothing stripped.
    pub exact: bool,
    /// The id pins an effort the entry does not (`gpt-5.5-high` on `gpt-5.5`):
    /// the entry's effort ladder is not this id's.
    pub effort_variant: bool,
}

/// The id with its pure decorations removed: bracketed reseller tags, the
/// vendor namespace, dotted region and vendor prefixes (`global.anthropic.`).
/// `None` for an opaque gateway id (`@modal/GLM-5-2-FP8`), whose spelling says
/// nothing reliable about the model behind it.
pub fn core(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.starts_with('@') {
        return None;
    }
    let unbracketed = strip_brackets(trimmed);
    let mut bare = unbracketed.rsplit('/').next().unwrap_or(unbracketed).trim();
    while let Some(rest) = strip_dotted_prefix(bare) {
        bare = rest;
    }
    (!bare.is_empty()).then_some(bare)
}

/// The key an id (already through [`core`]) is listed under. See the module docs.
pub fn key_of(id: &str) -> String {
    match id.split_once(':') {
        Some((name, tag)) if !is_neutral_tag(tag) => {
            canonical_model_id(&format!("{name}-{}", tag.replace(':', "-")))
        }
        Some((name, _)) => canonical_model_id(name),
        None => canonical_model_id(id),
    }
}

/// The catalog entry `raw` names, through `lookup` (catalog key → entry).
pub fn resolve<'a, T>(
    raw: &str,
    lookup: impl Fn(&str) -> Option<&'a T>,
) -> Option<Resolved<'a, T>> {
    let first = key_of(core(raw)?);
    let origin = Identity::of(&first);
    let chain = decoration_chain(first.clone());
    // The spelling as given first, then the same keys with their version
    // moved (`claude-4-sonnet` → `claude-sonnet-4`).
    let reordered = chain
        .iter()
        .flat_map(|(key, effort_variant)| {
            version_moves(key)
                .into_iter()
                .map(|moved| (moved, *effort_variant))
        })
        .collect::<Vec<_>>();
    for (key, effort_variant) in chain.into_iter().chain(reordered) {
        let Some(entry) = lookup(&key) else {
            continue;
        };
        if origin.agrees(&Identity::of(&key)) {
            return Some(Resolved {
                exact: key == first,
                entry,
                key,
                effort_variant,
            });
        }
    }
    None
}

/// What a key says about the model it names, decorations aside. Two keys may
/// name the same model only when every part they both state agrees.
#[derive(Debug, PartialEq, Eq)]
pub struct Identity {
    /// Letter-only words (`claude`, `opus`, `pro`, `mini`), sorted.
    family: Vec<String>,
    /// Words with digits that are not sizes (`5`, `4o`, `qwen3`, `k2`), in order.
    revision: Vec<String>,
    /// Parameter sizes (`120b`, `a3b`), sorted.
    size: Vec<String>,
    thinking: bool,
    effort: Option<&'static str>,
}

impl Identity {
    pub fn of(key: &str) -> Self {
        let mut effort = None;
        let mut core = key.to_string();
        for (stripped, marker) in decoration_steps(key) {
            if marker.is_some() {
                effort = marker;
            }
            core = stripped;
        }
        let mut family = Vec::new();
        let mut revision = Vec::new();
        let mut size = Vec::new();
        let mut thinking = false;
        for word in core
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
        {
            if word == "thinking" {
                thinking = true;
            } else if is_size(word) {
                size.push(word.to_string());
            } else if word.bytes().any(|b| b.is_ascii_digit()) {
                revision.push(word.to_string());
            } else {
                family.push(word.to_string());
            }
        }
        family.sort();
        size.sort();
        Self {
            family,
            revision,
            size,
            thinking,
            effort,
        }
    }

    /// Same family words, revision, size and thinking variant; an effort only
    /// one side pins is no evidence either way.
    pub fn agrees(&self, other: &Identity) -> bool {
        self.family == other.family
            && self.revision == other.revision
            && self.size == other.size
            && self.thinking == other.thinking
            && (self.effort.is_none() || other.effort.is_none() || self.effort == other.effort)
    }
}

/// `key` with its version number moved among the other words: gateways spell
/// `claude-4-sonnet` where the catalog lists `claude-sonnet-4`, and the other
/// way round. Only a key with exactly one run of all-digit words is moved
/// (`claude-3-7-sonnet`'s `3-7` is one run; `qwen3`, `4o`, `k2` are words, not
/// versions), and every position is offered: [`resolve`] accepts whichever the
/// catalog lists, if its [`Identity`] agrees.
fn version_moves(key: &str) -> Vec<String> {
    let numeric = |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit());
    let words: Vec<&str> = key.split('-').collect();
    let Some(start) = words.iter().position(|word| numeric(word)) else {
        return Vec::new();
    };
    let len = words[start..]
        .iter()
        .take_while(|word| numeric(word))
        .count();
    if words[start + len..].iter().any(|word| numeric(word)) {
        return Vec::new();
    }
    let version = &words[start..start + len];
    let rest: Vec<&str> = words[..start]
        .iter()
        .chain(&words[start + len..])
        .copied()
        .collect();
    (0..=rest.len())
        .filter(|at| *at != start)
        .map(|at| {
            let mut moved = rest[..at].to_vec();
            moved.extend_from_slice(version);
            moved.extend_from_slice(&rest[at..]);
            moved.join("-")
        })
        .collect()
}

/// `key`, then `key` with one more trailing decoration removed at each step,
/// with whether an effort marker has been removed by then.
fn decoration_chain(key: String) -> Vec<(String, bool)> {
    let steps = decoration_steps(&key);
    let mut chain = vec![(key, false)];
    let mut effort_variant = false;
    for (stripped, marker) in steps {
        effort_variant |= marker.is_some();
        chain.push((stripped, effort_variant));
    }
    chain
}

/// The successive strippings of `key`'s trailing decorations, each with the
/// effort marker it removed, if any.
fn decoration_steps(key: &str) -> Vec<(String, Option<&'static str>)> {
    let mut steps = Vec::new();
    let mut current = key.to_string();
    while let Some((next, marker)) = strip_decoration(&current) {
        steps.push((next.clone(), marker));
        current = next;
    }
    steps
}

/// One trailing decoration off `key`: a neutral marker, an effort marker, a
/// `-0613`-style snapshot tag or a Bedrock `-v1` — the last two only while the
/// rest still carries a version, so `deepseek-v3` and `mistral-large-2411` keep
/// theirs. Never leaves an empty key.
fn strip_decoration(key: &str) -> Option<(String, Option<&'static str>)> {
    if let Some(rest) = key.strip_suffix("-extra-high").filter(|r| !r.is_empty()) {
        return Some((rest.to_string(), Some("xhigh")));
    }
    let (rest, last) = key.rsplit_once('-')?;
    if rest.is_empty() {
        return None;
    }
    if NEUTRAL_MARKERS.contains(&last) {
        return Some((rest.to_string(), None));
    }
    if let Some(marker) = EFFORT_MARKERS.iter().find(|marker| **marker == last) {
        return Some((rest.to_string(), Some(marker)));
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // `-0613`, `-001`, and a packed date left behind a Bedrock suffix
    // (`-20250929-v1`); one or two digits are a version (`opus-5-5`).
    let snapshot = last.len() >= 3 && digits(last);
    let bedrock = last.strip_prefix('v').is_some_and(digits);
    let versioned_rest = rest
        .split('-')
        .any(|word| word.bytes().any(|b| b.is_ascii_digit()));
    ((snapshot || bedrock) && versioned_rest).then(|| (rest.to_string(), None))
}

/// `120b`, `1b`, `500m`, `a3b`, `e4b`: a parameter count, not a version.
fn is_size(word: &str) -> bool {
    let body = word
        .strip_prefix(['a', 'e'])
        .filter(|rest| rest.ends_with('b'))
        .unwrap_or(word);
    let Some(number) = body.strip_suffix(['b', 'm']) else {
        return false;
    };
    !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn is_neutral_tag(tag: &str) -> bool {
    let head = tag.split('@').next().unwrap_or(tag);
    let bedrock = (1..=2).contains(&head.len()) && head.bytes().all(|b| b.is_ascii_digit());
    bedrock || NEUTRAL_TAGS.contains(&tag.to_ascii_lowercase().as_str())
}

/// `[Kiro] claude-opus-4-8 [假流]` → `claude-opus-4-8`. An id that is nothing
/// but brackets stays as it is.
fn strip_brackets(id: &str) -> &str {
    let mut s = id;
    loop {
        let before = s;
        for (open, close) in [('[', ']'), ('【', '】')] {
            if s.starts_with(open)
                && let Some(end) = s.find(close)
            {
                s = s[end + close.len_utf8()..].trim_start();
            }
            if s.ends_with(close)
                && let Some(start) = s.rfind(open)
                && start > 0
            {
                s = s[..start].trim_end();
            }
        }
        if s.is_empty() {
            return id;
        }
        if s == before {
            return s;
        }
    }
}

/// `global.anthropic.claude-…` → `anthropic.claude-…`: a leading word of
/// letters and dashes followed by a dot. A dot after a digit is a version
/// (`gpt-5.5`), never a prefix.
fn strip_dotted_prefix(id: &str) -> Option<&str> {
    let (head, rest) = id.split_once('.')?;
    let prefix = head.starts_with(|c: char| c.is_ascii_alphabetic())
        && head.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
    (prefix && !rest.is_empty()).then_some(rest)
}

#[cfg(test)]
#[path = "identity_tests.rs"]
mod identity_tests;
