//! Subscription plans and the API price they show for reference.
//!
//! A plan (Qwen Token Plan, Z.AI Coding Plan, Kimi Code, ...) bills a flat fee,
//! so the reference catalog lists its models at cost 0. That zero means
//! "included in the plan", never "free": it is skipped, and the model shows
//! the pay-per-token price of the same model instead, marked
//! [`PriceKind::PlanReference`](pled_harness_types::PriceKind). `–` stays only when
//! no such price exists.
//!
//! Where the reference price comes from, in order, each step matching the
//! model id exactly before its normalised form (snapshot dates `-0731`,
//! `-1017`, a trailing `-preview`; see [`super::identity`]):
//!
//! 1. the plan's pay-per-token sibling host(s) ([`Plan::refs`]);
//! 2. the host of the model's own vendor, by id family ([`FAMILIES`]);
//! 3. the sibling's other-region host ([`Plan::regional`]): a model the plan's own
//!    region does not sell per token is still priced by its seller elsewhere.
//!
//! A custom provider whose `base_url` is a plan builtin's endpoint is that
//! plan; an endpoint a plan shares with a pay-per-token builtin (the key
//! decides there, not the URL) is not guessed.

use pled_harness_types::Pricing;

use super::index::{RefModel, ReferenceIndex};
use crate::builtin::builtin_providers;
use crate::compat::host_of;

/// One subscription plan and the reference hosts that price its models.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    /// The builtin id (or the reference catalog's name for the same plan).
    pub id: &'static str,
    /// Reference hosts to read the API price from, best first.
    refs: &'static [&'static str],
    /// The same seller's host in another region, read after the vendor's own host.
    regional: &'static [&'static str],
}

impl Plan {
    /// The documented rolling model allowance, not a conversion of weekly credits.
    /// Percentages, opaque counts and the word "token" in a name are not evidence.
    pub fn billing_unit(&self) -> pled_harness_types::BillingUnit {
        use pled_harness_types::BillingUnit;
        match self.id {
            // limits/synthetic.rs: rollingFiveHourLimit counts requests.
            "synthetic" => BillingUnit::PlanRequests,
            // limits/zai.rs: the five-hour TOKENS_LIMIT on both endpoints.
            "zai-coding" | "zai-coding-plan" | "zhipuai-coding-plan" => BillingUnit::PlanTokens,
            _ => BillingUnit::Unknown,
        }
    }
}

const fn plan(id: &'static str, refs: &'static [&'static str]) -> Plan {
    Plan {
        id,
        refs,
        regional: &[],
    }
}

/// [`plan`] with the sibling's other-region host as the last resort.
const fn plan_or_region(
    id: &'static str,
    refs: &'static [&'static str],
    regional: &'static [&'static str],
) -> Plan {
    Plan { id, refs, regional }
}

static PLANS: &[Plan] = &[
    // The ChatGPT login is a subscription; `openai-api` is the metered key.
    plan("openai", &["openai"]),
    // No metered sibling: the vendor family supplies the reference.
    plan("synthetic", &[]),
    // models.dev lists DeepSeek V4.1 Flash at `alibaba-cn` only; without the region
    // fallback the intl plan's model had no price, which left the context economy
    // inert on it and let a helper role pick a pricier model (bench 2026-12-11).
    plan_or_region("alibaba-token-plan", &["alibaba"], &["alibaba-cn"]),
    plan_or_region("alibaba-token-plan-cn", &["alibaba-cn"], &["alibaba"]),
    plan_or_region("alibaba-coding-plan", &["alibaba"], &["alibaba-cn"]),
    plan_or_region("alibaba-coding-plan-cn", &["alibaba-cn"], &["alibaba"]),
    plan("zai-coding", &["zai"]),
    plan("zai-coding-plan", &["zai"]),
    plan("zhipuai-coding-plan", &["zhipuai"]),
    plan("kimi-code", &["moonshotai-cn", "moonshotai"]),
    plan("kimi-code-global", &["moonshotai", "moonshotai-cn"]),
    plan("kimi-code-plan-cn", &["moonshotai-cn", "moonshotai"]),
    plan("kimi-code-plan-global", &["moonshotai", "moonshotai-cn"]),
    plan("minimax-coding-plan", &["minimax"]),
    plan("minimax-coding-plan-cn", &["minimax-cn"]),
    plan("minimax-cn-coding-plan", &["minimax-cn"]),
    plan("volcengine-coding-plan", &["volcengine"]),
    plan("tencent-token-plan", &["tencent-tokenhub"]),
    plan("tencent-token-plan-intl", &["tencent-tokenhub"]),
    plan("tencent-coding-plan", &["tencent-tokenhub"]),
    plan("stepfun-step-plan", &["stepfun"]),
    plan("stepfun-ai-step-plan", &["stepfun-ai"]),
    plan("xiaomi-token-plan-ams", &["xiaomi"]),
    plan("xiaomi-token-plan-cn", &["xiaomi"]),
    plan("xiaomi-token-plan-sgp", &["xiaomi"]),
    plan("umans-ai-coding-plan", &["umans-ai"]),
    // A subscription whose own listing prices most models; the zeros are
    // plan-included, the rest falls back to the vendor.
    plan("opencode-go", &["opencode-go"]),
];

/// Model id prefix -> the vendor host that sells that family per token.
const FAMILIES: &[(&str, &str)] = &[
    ("deepseek", "deepseek"),
    ("glm", "zai"),
    ("qwen", "alibaba"),
    ("kimi", "moonshotai"),
    ("minimax", "minimax"),
];

/// The plan a provider is: a builtin plan by id, or any other provider whose
/// `base_url` is a plan builtin's endpoint.
pub fn plan_of(provider_id: &str, base_url: Option<&str>) -> Option<&'static Plan> {
    if crate::builtin::find_builtin(provider_id).is_some() {
        return by_id(provider_id);
    }
    by_id(provider_id).or_else(|| by_url(base_url.filter(|url| !url.trim().is_empty())?))
}

fn by_id(id: &str) -> Option<&'static Plan> {
    PLANS.iter().find(|plan| plan.id == id)
}

/// The builtin endpoint `url` points at, most specific first; `None` when the
/// best matches are not all plans (a shared endpoint is not guessed).
fn by_url(url: &str) -> Option<&'static Plan> {
    let (host, path) = (host_of(url), path_of(url));
    let mut best = 0usize;
    let mut found: Vec<&str> = Vec::new();
    for builtin in builtin_providers() {
        let score = if host_of(builtin.base_url) == host {
            let base = path_of(builtin.base_url);
            if !under(path, base) {
                continue;
            }
            base.len() + 2
        } else if builtin.hosts.iter().any(|h| *h == host) {
            1
        } else {
            continue;
        };
        if score > best {
            best = score;
            found.clear();
        }
        if score == best {
            found.push(builtin.id);
        }
    }
    let plans: Vec<_> = found.iter().filter_map(|id| by_id(id)).collect();
    if plans.len() == found.len() {
        plans.first().copied()
    } else {
        None
    }
}

fn path_of(url: &str) -> &str {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let path = rest.find('/').map_or("", |at| &rest[at..]);
    path.split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_end_matches('/')
}

/// `path` is `base` or below it.
fn under(path: &str, base: &str) -> bool {
    path.strip_prefix(base)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The pay-per-token price to show for `model` on `plan`, see the module docs.
/// A zero price is plan-included and never returned.
pub fn plan_price(index: &ReferenceIndex, plan: &Plan, model: &str) -> Option<Pricing> {
    let hosts: Vec<u16> = plan
        .refs
        .iter()
        .copied()
        .chain(family_host(model))
        .chain(plan.regional.iter().copied())
        .filter_map(|name| index.host(name))
        .collect();
    let paid = |entry: &RefModel, host: u16| entry.price_at(host).filter(is_paid);
    let lookup = |id: &str, exact_only: bool| {
        hosts.iter().find_map(|&host| {
            let found = index.resolve_where(id, |entry| paid(entry, host).is_some())?;
            (found.exact || !exact_only)
                .then(|| paid(found.entry, host))
                .flatten()
        })
    };
    lookup(model, true).or_else(|| {
        let bare = model.strip_suffix("-preview").unwrap_or(model);
        lookup(model, false).or_else(|| lookup(bare, false))
    })
}

fn is_paid(price: &Pricing) -> bool {
    price.input_per_m > 0.0 || price.output_per_m > 0.0
}

fn family_host(model: &str) -> Option<&'static str> {
    let id = super::identity::core(model)?.to_ascii_lowercase();
    FAMILIES
        .iter()
        .find(|(prefix, _)| id.starts_with(prefix))
        .map(|(_, host)| *host)
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod plan_tests;
