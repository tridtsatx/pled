//! The reference catalog parsed into what the picker needs: one entry per
//! model key ([`super::identity::key_of`]), folded across every host that
//! lists the model.
//!
//! The payload is models.dev's shape: `{ host: { models: { id: row } } }`.
//! Hosts disagree at the edges (a gateway that caps the window, one that lists
//! no effort dial), so each field takes the value most hosts state, ties to the
//! larger number or the longer ladder. Prices are not folded: a price is a fact
//! about one host, kept per host and only ever shown for that host
//! ([`RefModel::price_at`]).
//!
//! Caps: [`MAX_ENTRIES`] keys, [`MAX_HOSTS`] hosts, ids and names bounded; the
//! rest of the payload is dropped, with a log line.

use std::collections::HashMap;

use pled_harness_types::{Effort, ModelKind, PriceStep, PriceSteps, Pricing};
use serde::{Deserialize, Deserializer};

use super::identity;

/// Keys kept; the live catalog holds ~2.5k.
pub const MAX_ENTRIES: usize = 20_000;
/// Hosts kept; the live catalog has ~230.
pub const MAX_HOSTS: usize = 2_000;
/// Longer ids are skipped, longer names cut.
const MAX_ID_CHARS: usize = 160;
const MAX_NAME_CHARS: usize = 120;

/// One model as the reference catalog describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RefModel {
    pub name: Option<Box<str>>,
    pub context_window: Option<u32>,
    pub max_output: Option<u32>,
    pub reasoning: bool,
    /// The effort dial most hosts publish, in [`Effort::ALL`] order.
    pub efforts: Option<Box<[Effort]>>,
    pub vision: bool,
    pub audio: bool,
    /// Stated only for what is not a chat model.
    pub kind: Option<ModelKind>,
    pub intelligence: Option<f32>,
    pub tokens_per_sec: Option<f32>,
    prices: Box<[HostPrice]>,
}

impl RefModel {
    /// The price `host` (an index from [`ReferenceIndex::host`]) publishes.
    pub fn price_at(&self, host: u16) -> Option<Pricing> {
        self.prices
            .iter()
            .find(|price| price.host == host)
            .map(HostPrice::pricing)
    }
}

/// USD per million tokens at one host; `f32` keeps ~9k rows small.
#[derive(Clone, Debug, PartialEq)]
struct HostPrice {
    host: u16,
    input: f32,
    output: f32,
    cache_read: Option<f32>,
    cache_write: Option<f32>,
    /// Prices for longer prompts; empty for most rows (~1 in 9).
    steps: Box<[PriceStep]>,
    /// Listed under a `:tag` (`:free`): a cheaper twin of the plain row.
    tagged: bool,
}

impl HostPrice {
    fn pricing(&self) -> Pricing {
        let usd = |v: f32| f64::from(v);
        Pricing {
            input_per_m: usd(self.input),
            output_per_m: usd(self.output),
            cache_read_per_m: self.cache_read.map(usd),
            cache_write_per_m: self.cache_write.map(usd),
            steps: PriceSteps::from_steps(self.steps.iter().copied()),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct ReferenceIndex {
    entries: HashMap<Box<str>, RefModel>,
    hosts: Vec<Box<str>>,
}

impl ReferenceIndex {
    /// Parse the (decompressed) payload.
    pub fn parse(json: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(json).map(Self::from_hosts)
    }

    pub(super) fn from_reader(reader: impl std::io::Read) -> Result<Self, serde_json::Error> {
        serde_json::from_reader(reader).map(Self::from_hosts)
    }

    fn from_hosts(raw: HashMap<String, Lenient<RawHost>>) -> Self {
        Self::fold(
            raw.into_iter()
                .filter_map(|(host, body)| body.into_inner().map(|body| (host, body)))
                .collect(),
        )
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The index of the host the catalog calls `name`.
    pub fn host(&self, name: &str) -> Option<u16> {
        self.hosts
            .iter()
            .position(|host| &**host == name)
            .and_then(|at| u16::try_from(at).ok())
    }

    /// The entry a provider's model id names — see [`identity::resolve`].
    pub fn resolve(&self, model: &str) -> Option<identity::Resolved<'_, RefModel>> {
        identity::resolve(model, |key| self.entries.get(key))
    }

    /// Like [`Self::resolve`], skipping entries `accept` refuses, so a
    /// shorter spelling of the id can still be found.
    pub fn resolve_where(
        &self,
        model: &str,
        accept: impl Fn(&RefModel) -> bool,
    ) -> Option<identity::Resolved<'_, RefModel>> {
        identity::resolve(model, |key| self.entries.get(key).filter(|e| accept(e)))
    }

    fn fold(mut hosts: Vec<(String, RawHost)>) -> Self {
        // A stable host order, so a fold is reproducible and `host` indices
        // do not depend on the hasher.
        hosts.sort_by(|a, b| a.0.cmp(&b.0));
        if hosts.len() > MAX_HOSTS {
            log::warn!(
                "reference catalog lists {} hosts; keeping {MAX_HOSTS}",
                hosts.len()
            );
            hosts.truncate(MAX_HOSTS);
        }
        let mut votes: HashMap<String, Votes> = HashMap::new();
        let mut names = Vec::with_capacity(hosts.len());
        let mut dropped = 0usize;
        for (at, (host, body)) in hosts.into_iter().enumerate() {
            let host_index = u16::try_from(at).unwrap_or(u16::MAX);
            names.push(host.into_boxed_str());
            // Rows in id order: a tie between two names goes to the first,
            // and that must not depend on the hasher.
            let mut rows: Vec<(String, Lenient<RawModel>)> = body.models.into_iter().collect();
            rows.sort_by(|a, b| a.0.cmp(&b.0));
            for (id, row) in rows {
                let Some(row) = row.into_inner() else {
                    continue;
                };
                if id.chars().count() > MAX_ID_CHARS {
                    continue;
                }
                let Some(core) = identity::core(&id) else {
                    continue;
                };
                let key = identity::key_of(core);
                if key.is_empty() {
                    continue;
                }
                if !votes.contains_key(&key) && votes.len() >= MAX_ENTRIES {
                    dropped += 1;
                    continue;
                }
                votes
                    .entry(key)
                    .or_default()
                    .add(host_index, core.contains(':'), row);
            }
        }
        if dropped > 0 {
            log::warn!("reference catalog: {dropped} models over the {MAX_ENTRIES} cap dropped");
        }
        Self {
            entries: votes
                .into_iter()
                .map(|(key, votes)| (key.into_boxed_str(), votes.fold()))
                .collect(),
            hosts: names,
        }
    }
}

/// What the hosts listing one key said, before the fold.
#[derive(Default)]
struct Votes {
    rows: u32,
    reasoning: u32,
    vision: u32,
    audio: u32,
    names: Vec<(String, u32)>,
    context: Vec<(u32, u32)>,
    output: Vec<(u32, u32)>,
    ladders: Vec<(Vec<Effort>, u32)>,
    kinds: Vec<(ModelKind, u32)>,
    intelligence: Option<f32>,
    tokens_per_sec: Option<f32>,
    prices: Vec<HostPrice>,
}

impl Votes {
    fn add(&mut self, host: u16, tagged: bool, row: RawModel) {
        self.rows += 1;
        if row.reasoning == Some(true) || row.ladder.is_some() {
            self.reasoning += 1;
        }
        if row.has_input_modality("image") {
            self.vision += 1;
        }
        if row.has_input_modality("audio") {
            self.audio += 1;
        }
        if let Some(name) = row.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            vote(&mut self.names, name.chars().take(MAX_NAME_CHARS).collect());
        }
        if let Some(limit) = &row.limit {
            if let Some(context) = tokens(limit.context) {
                vote(&mut self.context, context);
            }
            if let Some(output) = tokens(limit.output) {
                vote(&mut self.output, output);
            }
        }
        if let Some(ladder) = row.ladder {
            vote(&mut self.ladders, ladder);
        }
        if let Some(kind) = row.kind.as_deref().and_then(ModelKind::parse) {
            vote(&mut self.kinds, kind);
        }
        if self.intelligence.is_none() {
            self.intelligence = row.int.filter(|v| v.is_finite()).map(|v| v as f32);
        }
        if self.tokens_per_sec.is_none() {
            self.tokens_per_sec = row
                .tps
                .filter(|v| v.is_finite() && *v > 0.0)
                .map(|v| v as f32);
        }
        if let Some(price) = row.cost.as_ref().and_then(|cost| cost.price(host, tagged)) {
            match self.prices.iter_mut().find(|known| known.host == host) {
                // The plain row's price over its `:free` twin's.
                Some(known) if known.tagged && !tagged => *known = price,
                Some(_) => {}
                None => self.prices.push(price),
            }
        }
    }

    fn fold(self) -> RefModel {
        let majority = |yes: u32| yes * 2 >= self.rows && yes > 0;
        RefModel {
            name: winner(self.names, |_, _| false).map(String::into_boxed_str),
            context_window: winner(self.context, |a, b| a > b),
            max_output: winner(self.output, |a, b| a > b),
            reasoning: majority(self.reasoning),
            efforts: winner(self.ladders, |a, b| a.len() > b.len()).map(Vec::into_boxed_slice),
            vision: majority(self.vision),
            audio: majority(self.audio),
            kind: winner(self.kinds, |_, _| false).filter(|kind| *kind != ModelKind::Chat),
            intelligence: self.intelligence,
            tokens_per_sec: self.tokens_per_sec,
            prices: self.prices.into_boxed_slice(),
        }
    }
}

fn vote<T: PartialEq>(tally: &mut Vec<(T, u32)>, value: T) {
    match tally.iter_mut().find(|(known, _)| *known == value) {
        Some((_, count)) => *count += 1,
        None => tally.push((value, 1)),
    }
}

/// The most voted value; on a tie, the first one unless `better` prefers the
/// challenger.
fn winner<T>(tally: Vec<(T, u32)>, better: impl Fn(&T, &T) -> bool) -> Option<T> {
    let mut best: Option<(T, u32)> = None;
    for (value, count) in tally {
        let replace = match &best {
            None => true,
            Some((known, known_count)) => {
                count > *known_count || (count == *known_count && better(&value, known))
            }
        };
        if replace {
            best = Some((value, count));
        }
    }
    best.map(|(value, _)| value)
}

/// A positive token count that fits.
fn tokens(value: Option<f64>) -> Option<u32> {
    let value = value.filter(|v| v.is_finite() && *v >= 1.0)?;
    u32::try_from(value as u64).ok()
}

/// A value of the expected shape, or anything else — skipped rather than
/// failing the whole payload over one odd host or row.
#[derive(Deserialize)]
#[serde(untagged)]
enum Lenient<T> {
    Value(T),
    Other(serde::de::IgnoredAny),
}

impl<T> Lenient<T> {
    fn into_inner(self) -> Option<T> {
        match self {
            Lenient::Value(value) => Some(value),
            Lenient::Other(_) => None,
        }
    }
}

#[derive(Deserialize)]
struct RawHost {
    models: HashMap<String, Lenient<RawModel>>,
}

/// The fields of one models.dev row the index reads; the rest is skipped.
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawModel {
    name: Option<String>,
    kind: Option<String>,
    reasoning: Option<bool>,
    #[serde(rename = "reasoning_options", deserialize_with = "read_ladder")]
    ladder: Option<Vec<Effort>>,
    limit: Option<RawLimit>,
    cost: Option<RawCost>,
    modalities: Option<RawModalities>,
    int: Option<f64>,
    tps: Option<f64>,
}

impl RawModel {
    fn has_input_modality(&self, needle: &str) -> bool {
        self.modalities
            .as_ref()
            .and_then(|m| m.input.as_ref())
            .is_some_and(|input| input.iter().any(|kind| kind.as_str() == Some(needle)))
    }
}

// Compact the arrays before keeping rows for the deterministic host/id sort.
fn read_ladder<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<Effort>>, D::Error> {
    let Some(values) = Option::<Vec<RawOption>>::deserialize(d)?
        .into_iter()
        .flatten()
        .find(|option| option.kind.as_deref() == Some("effort"))
        .and_then(|option| option.values)
    else {
        return Ok(None);
    };
    let ladder: Vec<_> = Effort::ALL
        .into_iter()
        .filter(|effort| {
            values
                .iter()
                .any(|value| value.as_str() == Some(effort.as_str()))
        })
        .collect();
    Ok((!ladder.is_empty()).then_some(ladder))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawOption {
    #[serde(rename = "type")]
    kind: Option<String>,
    values: Option<Vec<serde_json::Value>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawLimit {
    context: Option<f64>,
    output: Option<f64>,
}

/// models.dev's `cost`. Prices by prompt length come as `tiers` (each with
/// the context size it starts above); older rows carry only
/// `context_over_200k`, a mirror of the same step whose name is not its
/// threshold (the tier next to it may start at 272k), so the tiers win.
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawCost {
    input: Option<f64>,
    output: Option<f64>,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
    tiers: Option<Lenient<Vec<Lenient<RawTier>>>>,
    context_over_200k: Option<Lenient<RawTier>>,
}

/// Where the unnamed `context_over_200k` step starts.
const OVER_200K: u32 = 200_000;

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawTier {
    input: Option<f64>,
    output: Option<f64>,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
    tier: Option<RawTierRange>,
}

/// `{"type": "context", "size": 272000}`: prompts over `size` tokens.
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawTierRange {
    #[serde(rename = "type")]
    kind: Option<String>,
    size: Option<f64>,
}

impl RawTier {
    /// The prompt size the tier starts above; only context tiers are priced.
    fn size(&self) -> Option<u32> {
        let range = self.tier.as_ref()?;
        let size = range.size.filter(|v| v.is_finite() && *v >= 1.0)?;
        (range.kind.as_deref() == Some("context"))
            .then(|| u32::try_from(size as u64).ok())
            .flatten()
    }

    fn step(&self, above: Option<u32>) -> Option<PriceStep> {
        let usd = |v: Option<f64>| v.filter(|v| v.is_finite() && *v >= 0.0).map(price_f32);
        Some(PriceStep {
            above_input_tokens: above?,
            input_per_m: usd(self.input)?,
            output_per_m: usd(self.output)?,
            cache_read_per_m: usd(self.cache_read),
            cache_write_per_m: usd(self.cache_write),
        })
    }
}

/// A price as the base columns hold it (`f32`), so a step and its base price
/// agree on how a rate like 0.0288 is written.
fn price_f32(v: f64) -> f64 {
    f64::from(v as f32)
}

impl RawCost {
    fn price(&self, host: u16, tagged: bool) -> Option<HostPrice> {
        let usd = |v: Option<f64>| v.filter(|v| v.is_finite() && *v >= 0.0).map(|v| v as f32);
        Some(HostPrice {
            host,
            input: usd(self.input)?,
            output: usd(self.output)?,
            cache_read: usd(self.cache_read),
            cache_write: usd(self.cache_write),
            steps: self.steps(),
            tagged,
        })
    }

    /// The price steps, cleaned and capped by [`PriceSteps::from_steps`].
    fn steps(&self) -> Box<[PriceStep]> {
        let tiers = match &self.tiers {
            Some(Lenient::Value(tiers)) => tiers.as_slice(),
            Some(Lenient::Other(_)) | None => &[],
        };
        let mut steps: Vec<PriceStep> = tiers
            .iter()
            .filter_map(|tier| match tier {
                Lenient::Value(tier) => tier.step(tier.size()),
                Lenient::Other(_) => None,
            })
            .collect();
        if steps.is_empty()
            && let Some(Lenient::Value(over)) = &self.context_over_200k
            && let Some(step) = over.step(Some(OVER_200K))
        {
            steps.push(step);
        }
        PriceSteps::from_steps(steps).as_slice().into()
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawModalities {
    input: Option<Vec<serde_json::Value>>,
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod index_tests;
