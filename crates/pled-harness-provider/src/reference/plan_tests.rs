use pled_harness_types::{ModelInfo, ModelRoute, PriceKind};

use super::super::enrich::{Pins, PriceSource, enrich};
use pled_harness_types::Pricing;

use super::*;

/// models.dev's shape: plan hosts list every model at cost 0, the
/// pay-per-token hosts carry the prices.
const PAYLOAD: &str = r#"{
  "alibaba-token-plan": { "models": {
    "glm-5.4": { "name": "GLM-5.4", "cost": { "input": 0, "output": 0 } },
    "qwen3.7-plus": { "name": "Qwen3.7 Plus", "cost": { "input": 0, "output": 0 } },
    "deepseek-v4-flash-0731": { "name": "DeepSeek V4 Flash", "cost": { "input": 0, "output": 0 } },
    "kimi-k2.7-code": { "name": "Kimi K2.7 Code", "cost": { "input": 0, "output": 0 } },
    "mystery-1": { "name": "Mystery", "cost": { "input": 0, "output": 0 } }
  }},
  "alibaba": { "models": {
    "glm-5.4": { "name": "GLM-5.4", "cost": { "input": 1.4, "output": 4.4, "cache_read": 0.28 } },
    "qwen3.7-plus": { "name": "Qwen3.7 Plus", "cost": { "input": 0.276, "output": 1.1 } },
    "deepseek-v4-flash": { "name": "DeepSeek V4 Flash", "cost": { "input": 0.44, "output": 0.9 } }
  }},
  "deepseek": { "models": {
    "deepseek-v4-flash": { "name": "DeepSeek V4 Flash", "cost": { "input": 0.14, "output": 0.28 } }
  }},
  "moonshotai": { "models": {
    "kimi-k2.7-code": { "name": "Kimi K2.7 Code", "cost": { "input": 0.95, "output": 4 } }
  }},
  "zai": { "models": {
    "glm-5.4": { "name": "GLM-5.4", "cost": { "input": 1.2, "output": 4 } },
    "glm-5.3-flash": { "name": "GLM-5.3 Flash", "cost": { "input": 0.1, "output": 0.3 } }
  }},
  "opencode-go": { "models": {
    "glm-5.4": { "cost": { "input": 1.4, "output": 4.4 } },
    "beam-free": { "cost": { "input": 0, "output": 0 } }
  }}
}"#;

fn index() -> ReferenceIndex {
    ReferenceIndex::parse(PAYLOAD.as_bytes()).expect("payload parses")
}

fn price(plan_id: &str, model: &str) -> Option<(f64, f64)> {
    let plan = by_id(plan_id).expect("known plan");
    // The index keeps prices as f32.
    let round = |v: f64| (v * 1000.0).round() / 1000.0;
    plan_price(&index(), plan, model).map(|p| (round(p.input_per_m), round(p.output_per_m)))
}

#[test]
fn a_plan_model_shows_its_sibling_hosts_api_price() {
    assert_eq!(price("alibaba-token-plan", "glm-5.4"), Some((1.4, 4.4)));
    assert_eq!(
        price("alibaba-token-plan", "qwen3.7-plus"),
        Some((0.276, 1.1))
    );
    // The sibling of the zai plan is zai, not the plan's own zero row.
    assert_eq!(price("zai-coding-plan", "glm-5.4"), Some((1.2, 4.0)));
}

#[test]
fn a_snapshot_dated_id_falls_back_to_its_normalised_key() {
    // `-0731` is a date tag: the sibling lists `deepseek-v4-flash`.
    assert_eq!(
        price("alibaba-token-plan", "deepseek-v4-flash-0731"),
        Some((0.44, 0.9))
    );
}

#[test]
fn the_vendors_own_host_by_id_family_comes_after_the_sibling() {
    // No `kimi` at the alibaba sibling: the moonshot host prices it, and a
    // trailing `-preview` is not part of the identity.
    assert_eq!(
        price("alibaba-token-plan", "kimi-k2.7-code"),
        Some((0.95, 4.0))
    );
    assert_eq!(
        price("alibaba-token-plan", "kimi-k2.7-code-preview"),
        Some((0.95, 4.0))
    );
    // A vendor-namespaced id keeps its family.
    assert_eq!(
        price("minimax-coding-plan", "deepseek/deepseek-v4-flash"),
        Some((0.14, 0.28)),
        "no minimax host in the catalog: the deepseek family host answers"
    );
}

#[test]
fn an_exact_id_at_a_later_host_beats_a_normalised_one_at_an_earlier_host() {
    // alibaba lists only the dateless `deepseek-v4-flash`; the exact id at the
    // deepseek host would win over alibaba's normalised match.
    let json = br#"{
      "alibaba": {"models": {"deepseek-v4-flash": {"cost": {"input": 0.44, "output": 0.9}}}},
      "deepseek": {"models": {"deepseek-v4-flash-0731": {"cost": {"input": 0.14, "output": 0.28}}}}
    }"#;
    let index = ReferenceIndex::parse(json).expect("parses");
    let plan = by_id("alibaba-token-plan").expect("plan");
    let got = plan_price(&index, plan, "deepseek-v4-flash-0731").expect("priced");
    assert_eq!(
        (got.input_per_m as f32, got.output_per_m as f32),
        (0.14, 0.28)
    );
}

#[test]
fn the_other_region_prices_what_neither_the_sibling_nor_the_vendor_lists() {
    // models.dev 2026-12-11: DeepSeek V4.1 Flash only at `alibaba-cn`; V4 Pro at both
    // `deepseek` and `alibaba-cn`, where the vendor's own price wins.
    let json = br#"{
      "alibaba": {"models": {"qwen4-max": {"cost": {"input": 1.413, "output": 4.24}}}},
      "alibaba-cn": {"models": {
        "deepseek-v4.1-flash": {"cost": {"input": 0.3, "output": 1.19}},
        "deepseek-v4-pro": {"cost": {"input": 1.65, "output": 3.3}}
      }},
      "deepseek": {"models": {"deepseek-v4-pro": {"cost": {"input": 0.66, "output": 1.98}}}}
    }"#;
    let index = ReferenceIndex::parse(json).expect("parses");
    let plan = by_id("alibaba-token-plan").expect("plan");
    let got = |model: &str| {
        plan_price(&index, plan, model).map(|p| (p.input_per_m as f32, p.output_per_m as f32))
    };
    assert_eq!(got("deepseek-v4.1-flash"), Some((0.3, 1.19)));
    assert_eq!(got("deepseek-v4-pro"), Some((0.66, 1.98)));
    assert_eq!(got("qwen4-max"), Some((1.413, 4.24)));
    // A plan without a regional host stays as it was.
    let zai = by_id("zai-coding-plan").expect("plan");
    assert_eq!(plan_price(&index, zai, "deepseek-v4.1-flash"), None);
}

#[test]
fn zero_is_plan_included_and_never_a_price() {
    assert_eq!(price("alibaba-token-plan", "mystery-1"), None);
    // opencode-go's own free rows stay unpriced, its paid rows keep theirs.
    assert_eq!(price("opencode-go", "beam-free"), None);
    assert_eq!(price("opencode-go", "glm-5.4"), Some((1.4, 4.4)));
}

#[test]
fn plans_are_recognised_by_id_and_by_endpoint() {
    for id in [
        "alibaba-token-plan",
        "alibaba-coding-plan-cn",
        "zai-coding",
        "zhipuai-coding-plan",
        "kimi-code",
        "kimi-code-global",
        "minimax-coding-plan",
        "volcengine-coding-plan",
        "tencent-token-plan",
        "stepfun-step-plan",
        "opencode-go",
        "openai",
    ] {
        assert_eq!(plan_of(id, None).map(|p| p.id), Some(id), "{id}");
    }
    for id in [
        "openai-api",
        "alibaba",
        "zai",
        "moonshot",
        "minimax",
        "opencode-zen",
    ] {
        assert_eq!(plan_of(id, None), None, "{id} is pay-per-token");
    }
    // The owner's custom `Qwen` entry on the token-plan endpoint.
    let url = "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1";
    assert_eq!(
        plan_of("Qwen", Some(url)).map(|p| p.id),
        Some("alibaba-token-plan")
    );
    assert_eq!(
        plan_of(
            "Qwen",
            Some("https://token-plan.ap-southeast-1.maas.aliyuncs.com/x")
        )
        .map(|p| p.id),
        Some("alibaba-token-plan")
    );
    assert_eq!(
        plan_of("mine", Some("https://api.z.ai/api/coding/paas/v4/")).map(|p| p.id),
        Some("zai-coding")
    );
    assert_eq!(
        plan_of("mine", Some("https://api.z.ai/api/paas/v4")),
        None,
        "same host, pay-per-token path"
    );
    assert_eq!(
        plan_of("mine", Some("https://api.minimax.io/v1")),
        None,
        "an endpoint plan and metered keys share: not guessed"
    );
    assert_eq!(plan_of("mine", Some("https://example.com/v1")), None);
    assert_eq!(plan_of("mine", Some("  ")), None);
    assert_eq!(plan_of("mine", None), None);
}

#[test]
fn quota_units_follow_the_documented_window_not_the_plan_name() {
    use pled_harness_types::BillingUnit;
    let unit = |id, url| plan_of(id, url).unwrap().billing_unit();
    assert_eq!(unit("synthetic", None), BillingUnit::PlanRequests);
    assert_eq!(unit("zhipuai-coding-plan", None), BillingUnit::PlanTokens);
    assert_eq!(
        unit("alias", Some("https://api.z.ai/api/coding/paas/v4")),
        BillingUnit::PlanTokens
    );
    assert_eq!(unit("alibaba-token-plan", None), BillingUnit::Unknown);
    assert_eq!(unit("opencode-go", None), BillingUnit::Unknown);
    assert_eq!(price("synthetic", "hf:zai-org/GLM-5.4"), Some((1.2, 4.0)));
}

fn row(provider: &str, model: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, model),
        display_name: pled_harness_types::prettify_model_name(model),
        ..Default::default()
    }
}

#[test]
fn enrich_marks_a_plan_price_as_a_reference() {
    let index = index();
    let url = "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1";
    let source = PriceSource::of("Qwen", Some(url), &index);
    assert!(matches!(source, PriceSource::Plan(_)));
    let mut info = row("Qwen", "glm-5.4");
    enrich(&mut info, &index, source, Pins::default());
    assert_eq!(info.pricing.map(|p| p.input_per_m as f32), Some(1.4));
    assert_eq!(info.price_kind, PriceKind::PlanReference);

    // Without a reference there is no price and no mark.
    let mut unknown = row("Qwen", "mystery-1");
    enrich(&mut unknown, &index, source, Pins::default());
    assert_eq!(
        (unknown.pricing, unknown.price_kind),
        (None, PriceKind::Api)
    );

    // A pay-per-token provider keeps its own price as an API price.
    let source = PriceSource::of("alibaba", None, &index);
    let mut info = row("alibaba", "glm-5.4");
    enrich(&mut info, &index, source, Pins::default());
    assert_eq!(info.pricing.map(|p| p.input_per_m as f32), Some(1.4));
    assert_eq!(info.price_kind, PriceKind::Api);

    // A price the provider or providers.toml states is left alone.
    let source = PriceSource::of("Qwen", Some(url), &index);
    let mut pinned = row("Qwen", "glm-5.4");
    pinned.pricing = Some(Pricing {
        input_per_m: 9.0,
        output_per_m: 9.0,
        ..Pricing::default()
    });
    enrich(&mut pinned, &index, source, Pins::default());
    assert_eq!(pinned.pricing.map(|p| p.input_per_m), Some(9.0));
    assert_eq!(pinned.price_kind, PriceKind::Api);
}
