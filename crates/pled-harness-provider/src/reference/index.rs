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
use serde::Deserializer;
use serde::de::{self, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};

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

    fn paid_price_at(&self, host: u16) -> Option<Pricing> {
        self.prices
            .iter()
            .find(|price| price.host == host && !price.tagged && price.is_paid())
            .or_else(|| {
                self.prices
                    .iter()
                    .find(|price| price.host == host && price.is_paid())
            })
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
    fn is_paid(&self) -> bool {
        (self.input.is_finite() && self.input > 0.0)
            || (self.output.is_finite() && self.output > 0.0)
    }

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
        let mut de = serde_json::Deserializer::from_slice(json);
        let hosts = HostsSeed.deserialize(&mut de)?;
        de.end()?;
        Ok(Self::fold(hosts))
    }

    pub(super) fn from_reader(reader: impl std::io::Read) -> Result<Self, serde_json::Error> {
        let mut de = serde_json::Deserializer::from_reader(reader);
        let hosts = HostsSeed.deserialize(&mut de)?;
        de.end()?;
        Ok(Self::fold(hosts))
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

    /// Reference pay-per-token API price for estimating API-equivalent value on
    /// subscriptions, OAuth logins, CLI transports, or gateways.
    ///
    /// Returns `None` for local-only providers (`ollama`, `lmstudio`, etc.) and for
    /// genuinely unpriced/proprietary models absent from the catalog (e.g. `swe-2-1`).
    pub fn reference_api_price(&self, provider_id: &str, model_id: &str) -> Option<Pricing> {
        let lower_provider = provider_id.trim().to_ascii_lowercase();
        if matches!(
            lower_provider.as_str(),
            "ollama" | "lmstudio" | "llama.cpp" | "llamacpp" | "vllm-local"
        ) {
            return None;
        }
        let resolved = self.resolve_where(model_id, |entry| {
            entry.prices.iter().any(HostPrice::is_paid)
        })?;
        let entry = resolved.entry;

        // 1. First-party host matching the provider itself.
        if let Some(host_name) = super::enrich::first_party_host(&lower_provider)
            && let Some(host_idx) = self.host(host_name)
            && let Some(price) = entry.paid_price_at(host_idx)
        {
            return Some(price);
        }

        // 2. Vendor family hosts inferred from model id.
        let lower_model = model_id.trim().to_ascii_lowercase();
        let bare = lower_model.rsplit('/').next().unwrap_or(&lower_model);
        let family_hosts: &[&str] = if bare.contains("claude") {
            &["anthropic"]
        } else if bare.starts_with("gpt")
            || bare.starts_with("o1")
            || bare.starts_with("o3")
            || bare.starts_with("o4")
            || bare.starts_with("codex")
            || bare.starts_with("chatgpt")
        {
            &["openai"]
        } else if bare.contains("gemini") {
            &["google"]
        } else if bare.contains("grok") {
            &["xai"]
        } else if bare.contains("deepseek") {
            &["deepseek"]
        } else if bare.contains("qwen") || bare.contains("qwq") {
            &["alibaba", "alibaba-cn"]
        } else if bare.contains("glm") {
            &["zai", "zhipuai"]
        } else if bare.contains("kimi") || bare.contains("moonshot") {
            &["moonshotai", "moonshotai-cn"]
        } else if bare.contains("minimax") {
            &["minimax", "minimax-cn"]
        } else if bare.contains("mistral")
            || bare.contains("codestral")
            || bare.contains("devstral")
            || bare.contains("pixtral")
        {
            &["mistral"]
        } else if bare.contains("llama") {
            &["togetherai", "groq", "fireworks-ai", "deepinfra"]
        } else {
            &[]
        };
        for host_name in family_hosts {
            if let Some(host_idx) = self.host(host_name)
                && let Some(price) = entry.paid_price_at(host_idx)
            {
                return Some(price);
            }
        }

        // 3. Canonical major API hosts, then any untagged paid host, then any paid host.
        const PREFERRED: &[&str] = &[
            "openrouter",
            "anthropic",
            "openai",
            "google",
            "deepseek",
            "alibaba",
            "togetherai",
            "fireworks-ai",
            "groq",
            "cerebras",
            "xai",
            "mistral",
            "moonshotai",
            "zai",
            "minimax",
        ];
        for host_name in PREFERRED {
            if let Some(host_idx) = self.host(host_name)
                && let Some(price) = entry.paid_price_at(host_idx)
            {
                return Some(price);
            }
        }
        entry
            .prices
            .iter()
            .find(|price| !price.tagged && price.is_paid())
            .or_else(|| entry.prices.iter().find(|price| price.is_paid()))
            .map(HostPrice::pricing)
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
            let mut rows = body.models;
            rows.sort_by(|a, b| a.0.cmp(&b.0));
            for (id, row) in rows {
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
        if row.reasoning == Some(true) || row.ladder_mask != 0 {
            self.reasoning += 1;
        }
        if row.vision {
            self.vision += 1;
        }
        if row.audio {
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
        if row.ladder_mask != 0 {
            let ladder: Vec<Effort> = Effort::ALL
                .into_iter()
                .enumerate()
                .filter(|(idx, _)| (row.ladder_mask & (1u32 << idx)) != 0)
                .map(|(_, effort)| effort)
                .collect();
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

/// Result of streaming a field value without buffering into `serde::__private::de::Content`.
enum Parsed<T> {
    Ok(T),
    Malformed,
}

fn drain_seq<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<(), A::Error> {
    while seq.next_element::<IgnoredAny>()?.is_some() {}
    Ok(())
}

fn drain_map<'de, A: MapAccess<'de>>(mut map: A) -> Result<(), A::Error> {
    while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
    Ok(())
}

struct HostsSeed;

impl<'de> DeserializeSeed<'de> for HostsSeed {
    type Value = Vec<(String, RawHost)>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(HostsVisitor)
    }
}

struct HostsVisitor;

impl<'de> Visitor<'de> for HostsVisitor {
    type Value = Vec<(String, RawHost)>;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a map of hosts")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut hosts = Vec::new();
        while let Some(host) = map.next_key::<String>()? {
            if let Some(body) = map.next_value_seed(HostSeed)? {
                hosts.push((host, body));
            }
        }
        Ok(hosts)
    }
}

struct RawHost {
    models: Vec<(String, RawModel)>,
}

struct HostSeed;

impl<'de> DeserializeSeed<'de> for HostSeed {
    type Value = Option<RawHost>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(HostVisitor)
    }
}

struct HostVisitor;

impl<'de> Visitor<'de> for HostVisitor {
    type Value = Option<RawHost>;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a host object or ignored value")
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(None)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut models = None;
        let mut malformed = false;
        while let Some(key) = map.next_key::<String>()? {
            if key == "models" {
                match map.next_value_seed(ModelsMapSeed)? {
                    Parsed::Ok(list) => models = Some(list),
                    Parsed::Malformed => malformed = true,
                }
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        if malformed {
            return Ok(None);
        }
        Ok(models.map(|models| RawHost { models }))
    }
}

struct ModelsMapSeed;

impl<'de> DeserializeSeed<'de> for ModelsMapSeed {
    type Value = Parsed<Vec<(String, RawModel)>>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(ModelsMapVisitor)
    }
}

struct ModelsMapVisitor;

impl<'de> Visitor<'de> for ModelsMapVisitor {
    type Value = Parsed<Vec<(String, RawModel)>>;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a map of models")
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut rows = Vec::new();
        while let Some(id) = map.next_key::<String>()? {
            if let Some(row) = map.next_value_seed(ModelRowSeed)? {
                rows.push((id, row));
            }
        }
        Ok(Parsed::Ok(rows))
    }
}

/// The fields of one models.dev row the index reads; the rest is skipped.
#[derive(Default)]
struct RawModel {
    name: Option<String>,
    kind: Option<String>,
    reasoning: Option<bool>,
    ladder_mask: u32,
    vision: bool,
    audio: bool,
    limit: Option<RawLimit>,
    cost: Option<RawCost>,
    int: Option<f64>,
    tps: Option<f64>,
}

struct ModelRowSeed;

impl<'de> DeserializeSeed<'de> for ModelRowSeed {
    type Value = Option<RawModel>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(ModelRowVisitor)
    }
}

struct ModelRowVisitor;

impl<'de> Visitor<'de> for ModelRowVisitor {
    type Value = Option<RawModel>;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a model object or ignored value")
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(None)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut row = RawModel::default();
        let mut malformed = false;
        while let Some(key) = map.next_key::<String>()? {
            if malformed {
                map.next_value::<IgnoredAny>()?;
                continue;
            }
            match key.as_str() {
                "name" => match map.next_value_seed(OptStringSeed)? {
                    Parsed::Ok(v) => row.name = v,
                    Parsed::Malformed => malformed = true,
                },
                "kind" => match map.next_value_seed(OptStringSeed)? {
                    Parsed::Ok(v) => row.kind = v,
                    Parsed::Malformed => malformed = true,
                },
                "reasoning" => match map.next_value_seed(OptBoolSeed)? {
                    Parsed::Ok(v) => row.reasoning = v,
                    Parsed::Malformed => malformed = true,
                },
                "reasoning_options" => match map.next_value_seed(OptLadderSeed)? {
                    Parsed::Ok(mask) => row.ladder_mask = mask,
                    Parsed::Malformed => malformed = true,
                },
                "limit" => match map.next_value_seed(OptLimitSeed)? {
                    Parsed::Ok(v) => row.limit = v,
                    Parsed::Malformed => malformed = true,
                },
                "cost" => match map.next_value_seed(OptCostSeed)? {
                    Parsed::Ok(v) => row.cost = v,
                    Parsed::Malformed => malformed = true,
                },
                "modalities" => match map.next_value_seed(OptModalitiesSeed)? {
                    Parsed::Ok((vision, audio)) => {
                        row.vision = vision;
                        row.audio = audio;
                    }
                    Parsed::Malformed => malformed = true,
                },
                "int" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => row.int = v,
                    Parsed::Malformed => malformed = true,
                },
                "tps" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => row.tps = v,
                    Parsed::Malformed => malformed = true,
                },
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok((!malformed).then_some(row))
    }
}

struct OptStringSeed;
impl<'de> DeserializeSeed<'de> for OptStringSeed {
    type Value = Parsed<Option<String>>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(OptStringVisitor)
    }
}
struct OptStringVisitor;
impl<'de> Visitor<'de> for OptStringVisitor {
    type Value = Parsed<Option<String>>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a string or null")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(None))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(Some(v.to_owned())))
    }
    fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(Some(v)))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        drain_map(map)?;
        Ok(Parsed::Malformed)
    }
}

struct OptBoolSeed;
impl<'de> DeserializeSeed<'de> for OptBoolSeed {
    type Value = Parsed<Option<bool>>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(OptBoolVisitor)
    }
}
struct OptBoolVisitor;
impl<'de> Visitor<'de> for OptBoolVisitor {
    type Value = Parsed<Option<bool>>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a boolean or null")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(None))
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(Some(v)))
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        drain_map(map)?;
        Ok(Parsed::Malformed)
    }
}

struct OptF64Seed;
impl<'de> DeserializeSeed<'de> for OptF64Seed {
    type Value = Parsed<Option<f64>>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(OptF64Visitor)
    }
}
struct OptF64Visitor;
impl<'de> Visitor<'de> for OptF64Visitor {
    type Value = Parsed<Option<f64>>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a number or null")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(None))
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(Some(v as f64)))
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(Some(v as f64)))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(Some(v)))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        drain_map(map)?;
        Ok(Parsed::Malformed)
    }
}

struct OptLadderSeed;
impl<'de> DeserializeSeed<'de> for OptLadderSeed {
    type Value = Parsed<u32>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(OptLadderVisitor)
    }
}
struct OptLadderVisitor;
impl<'de> Visitor<'de> for OptLadderVisitor {
    type Value = Parsed<u32>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("reasoning_options array or null")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(0))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        drain_map(map)?;
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut found_effort = false;
        let mut ladder_mask = 0u32;
        let mut malformed = false;
        while let Some(parsed) = seq.next_element_seed(ReasoningOptionSeed)? {
            match parsed {
                Parsed::Ok((is_effort, mask)) => {
                    if !found_effort && is_effort {
                        found_effort = true;
                        ladder_mask = mask;
                    }
                }
                Parsed::Malformed => malformed = true,
            }
        }
        Ok(if malformed {
            Parsed::Malformed
        } else {
            Parsed::Ok(ladder_mask)
        })
    }
}

struct ReasoningOptionSeed;
impl<'de> DeserializeSeed<'de> for ReasoningOptionSeed {
    type Value = Parsed<(bool, u32)>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(ReasoningOptionVisitor)
    }
}
struct ReasoningOptionVisitor;
impl<'de> Visitor<'de> for ReasoningOptionVisitor {
    type Value = Parsed<(bool, u32)>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a reasoning option object")
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut is_effort = false;
        let mut mask = 0u32;
        let mut malformed = false;
        while let Some(key) = map.next_key::<String>()? {
            if malformed {
                map.next_value::<IgnoredAny>()?;
                continue;
            }
            match key.as_str() {
                "type" => match map.next_value_seed(OptStringSeed)? {
                    Parsed::Ok(kind) => is_effort = kind.as_deref() == Some("effort"),
                    Parsed::Malformed => malformed = true,
                },
                "values" => match map.next_value_seed(OptEffortMaskSeed)? {
                    Parsed::Ok(m) => mask = m,
                    Parsed::Malformed => malformed = true,
                },
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(if malformed {
            Parsed::Malformed
        } else {
            Parsed::Ok((is_effort, mask))
        })
    }
}

struct OptEffortMaskSeed;
impl<'de> DeserializeSeed<'de> for OptEffortMaskSeed {
    type Value = Parsed<u32>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(OptEffortMaskVisitor)
    }
}
struct OptEffortMaskVisitor;
impl<'de> Visitor<'de> for OptEffortMaskVisitor {
    type Value = Parsed<u32>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("effort values array or null")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(0))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        drain_map(map)?;
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut mask = 0u32;
        while let Some(bit) = seq.next_element_seed(EffortBitSeed)? {
            mask |= bit;
        }
        Ok(Parsed::Ok(mask))
    }
}

struct EffortBitSeed;
impl<'de> DeserializeSeed<'de> for EffortBitSeed {
    type Value = u32;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(EffortBitVisitor)
    }
}
struct EffortBitVisitor;
impl<'de> Visitor<'de> for EffortBitVisitor {
    type Value = u32;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("any json value")
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        let bit = Effort::ALL
            .into_iter()
            .position(|effort| effort.as_str() == v)
            .map_or(0, |idx| 1u32 << idx);
        Ok(bit)
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(0)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(0)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(0)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(0)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(0)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(0)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(0)
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        drain_map(map)?;
        Ok(0)
    }
}

#[derive(Default)]
struct RawLimit {
    context: Option<f64>,
    output: Option<f64>,
}

struct OptLimitSeed;
impl<'de> DeserializeSeed<'de> for OptLimitSeed {
    type Value = Parsed<Option<RawLimit>>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(OptLimitVisitor)
    }
}
struct OptLimitVisitor;
impl<'de> Visitor<'de> for OptLimitVisitor {
    type Value = Parsed<Option<RawLimit>>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a limit object or null")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(None))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut limit = RawLimit::default();
        let mut malformed = false;
        while let Some(key) = map.next_key::<String>()? {
            if malformed {
                map.next_value::<IgnoredAny>()?;
                continue;
            }
            match key.as_str() {
                "context" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => limit.context = v,
                    Parsed::Malformed => malformed = true,
                },
                "output" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => limit.output = v,
                    Parsed::Malformed => malformed = true,
                },
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(if malformed {
            Parsed::Malformed
        } else {
            Parsed::Ok(Some(limit))
        })
    }
}

/// models.dev's `cost`. Prices by prompt length come as `tiers` (each with
/// the context size it starts above); older rows carry only
/// `context_over_200k`, a mirror of the same step whose name is not its
/// threshold (the tier next to it may start at 272k), so the tiers win.
#[derive(Default)]
struct RawCost {
    input: Option<f64>,
    output: Option<f64>,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
    tiers: Vec<RawTier>,
    context_over_200k: Option<RawTier>,
}

struct OptCostSeed;
impl<'de> DeserializeSeed<'de> for OptCostSeed {
    type Value = Parsed<Option<RawCost>>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(OptCostVisitor)
    }
}
struct OptCostVisitor;
impl<'de> Visitor<'de> for OptCostVisitor {
    type Value = Parsed<Option<RawCost>>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a cost object or null")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(None))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut cost = RawCost::default();
        let mut malformed = false;
        while let Some(key) = map.next_key::<String>()? {
            if malformed {
                map.next_value::<IgnoredAny>()?;
                continue;
            }
            match key.as_str() {
                "input" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => cost.input = v,
                    Parsed::Malformed => malformed = true,
                },
                "output" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => cost.output = v,
                    Parsed::Malformed => malformed = true,
                },
                "cache_read" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => cost.cache_read = v,
                    Parsed::Malformed => malformed = true,
                },
                "cache_write" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => cost.cache_write = v,
                    Parsed::Malformed => malformed = true,
                },
                "tiers" => {
                    cost.tiers = map.next_value_seed(LenientTiersSeed)?;
                }
                "context_over_200k" => {
                    cost.context_over_200k = map.next_value_seed(LenientTierSeed)?;
                }
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(if malformed {
            Parsed::Malformed
        } else {
            Parsed::Ok(Some(cost))
        })
    }
}

struct LenientTiersSeed;
impl<'de> DeserializeSeed<'de> for LenientTiersSeed {
    type Value = Vec<RawTier>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(LenientTiersVisitor)
    }
}
struct LenientTiersVisitor;
impl<'de> Visitor<'de> for LenientTiersVisitor {
    type Value = Vec<RawTier>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("tiers array or ignored value")
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Vec::new())
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Vec::new())
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Vec::new())
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Vec::new())
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Vec::new())
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Vec::new())
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Vec::new())
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        drain_map(map)?;
        Ok(Vec::new())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut tiers = Vec::new();
        while let Some(tier) = seq.next_element_seed(LenientTierSeed)? {
            if let Some(tier) = tier {
                tiers.push(tier);
            }
        }
        Ok(tiers)
    }
}

/// Where the unnamed `context_over_200k` step starts.
const OVER_200K: u32 = 200_000;

#[derive(Default)]
struct RawTier {
    input: Option<f64>,
    output: Option<f64>,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
    tier: Option<RawTierRange>,
}

struct LenientTierSeed;
impl<'de> DeserializeSeed<'de> for LenientTierSeed {
    type Value = Option<RawTier>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(LenientTierVisitor)
    }
}
struct LenientTierVisitor;
impl<'de> Visitor<'de> for LenientTierVisitor {
    type Value = Option<RawTier>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a tier object or ignored value")
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(None)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut tier = RawTier::default();
        let mut malformed = false;
        while let Some(key) = map.next_key::<String>()? {
            if malformed {
                map.next_value::<IgnoredAny>()?;
                continue;
            }
            match key.as_str() {
                "input" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => tier.input = v,
                    Parsed::Malformed => malformed = true,
                },
                "output" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => tier.output = v,
                    Parsed::Malformed => malformed = true,
                },
                "cache_read" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => tier.cache_read = v,
                    Parsed::Malformed => malformed = true,
                },
                "cache_write" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => tier.cache_write = v,
                    Parsed::Malformed => malformed = true,
                },
                "tier" => match map.next_value_seed(OptTierRangeSeed)? {
                    Parsed::Ok(v) => tier.tier = v,
                    Parsed::Malformed => malformed = true,
                },
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok((!malformed).then_some(tier))
    }
}

/// `{"type": "context", "size": 272000}`: prompts over `size` tokens.
#[derive(Default)]
struct RawTierRange {
    kind: Option<String>,
    size: Option<f64>,
}

struct OptTierRangeSeed;
impl<'de> DeserializeSeed<'de> for OptTierRangeSeed {
    type Value = Parsed<Option<RawTierRange>>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(OptTierRangeVisitor)
    }
}
struct OptTierRangeVisitor;
impl<'de> Visitor<'de> for OptTierRangeVisitor {
    type Value = Parsed<Option<RawTierRange>>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a tier range object or null")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Ok(None))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut range = RawTierRange::default();
        let mut malformed = false;
        while let Some(key) = map.next_key::<String>()? {
            if malformed {
                map.next_value::<IgnoredAny>()?;
                continue;
            }
            match key.as_str() {
                "type" => match map.next_value_seed(OptStringSeed)? {
                    Parsed::Ok(v) => range.kind = v,
                    Parsed::Malformed => malformed = true,
                },
                "size" => match map.next_value_seed(OptF64Seed)? {
                    Parsed::Ok(v) => range.size = v,
                    Parsed::Malformed => malformed = true,
                },
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(if malformed {
            Parsed::Malformed
        } else {
            Parsed::Ok(Some(range))
        })
    }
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
        let mut steps: Vec<PriceStep> = self
            .tiers
            .iter()
            .filter_map(|tier| tier.step(tier.size()))
            .collect();
        if steps.is_empty()
            && let Some(over) = &self.context_over_200k
            && let Some(step) = over.step(Some(OVER_200K))
        {
            steps.push(step);
        }
        PriceSteps::from_steps(steps).as_slice().into()
    }
}

struct OptModalitiesSeed;
impl<'de> DeserializeSeed<'de> for OptModalitiesSeed {
    type Value = Parsed<(bool, bool)>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(OptModalitiesVisitor)
    }
}
struct OptModalitiesVisitor;
impl<'de> Visitor<'de> for OptModalitiesVisitor {
    type Value = Parsed<(bool, bool)>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a modalities object or null")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Ok((false, false)))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut vision = false;
        let mut audio = false;
        let mut malformed = false;
        while let Some(key) = map.next_key::<String>()? {
            if malformed {
                map.next_value::<IgnoredAny>()?;
                continue;
            }
            if key == "input" {
                match map.next_value_seed(OptInputModalitiesSeed)? {
                    Parsed::Ok((v, a)) => {
                        vision = v;
                        audio = a;
                    }
                    Parsed::Malformed => malformed = true,
                }
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(if malformed {
            Parsed::Malformed
        } else {
            Parsed::Ok((vision, audio))
        })
    }
}

struct OptInputModalitiesSeed;
impl<'de> DeserializeSeed<'de> for OptInputModalitiesSeed {
    type Value = Parsed<(bool, bool)>;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(OptInputModalitiesVisitor)
    }
}
struct OptInputModalitiesVisitor;
impl<'de> Visitor<'de> for OptInputModalitiesVisitor {
    type Value = Parsed<(bool, bool)>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("input modalities array or null")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(Parsed::Ok((false, false)))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok(Parsed::Malformed)
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        drain_map(map)?;
        Ok(Parsed::Malformed)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut vision = false;
        let mut audio = false;
        while let Some(flags) = seq.next_element_seed(ModalityFlagSeed)? {
            vision |= flags.0;
            audio |= flags.1;
        }
        Ok(Parsed::Ok((vision, audio)))
    }
}

struct ModalityFlagSeed;
impl<'de> DeserializeSeed<'de> for ModalityFlagSeed {
    type Value = (bool, bool);
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(ModalityFlagVisitor)
    }
}
struct ModalityFlagVisitor;
impl<'de> Visitor<'de> for ModalityFlagVisitor {
    type Value = (bool, bool);
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("any json value")
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok((v == "image", v == "audio"))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok((false, false))
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok((false, false))
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok((false, false))
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok((false, false))
    }
    fn visit_bytes<E: de::Error>(self, _: &[u8]) -> Result<Self::Value, E> {
        Ok((false, false))
    }
    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok((false, false))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        drain_seq(seq)?;
        Ok((false, false))
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        drain_map(map)?;
        Ok((false, false))
    }
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod index_tests;
