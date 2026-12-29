use pled_harness_types::{Effort, ModelKind};

use super::*;

const PAYLOAD: &str = r#"{
  "anthropic": { "id": "anthropic", "name": "Anthropic", "models": {
    "claude-opus-5-5": {
      "id": "claude-opus-5-5", "name": "Claude Opus 5.5", "int": 57.6, "tps": 93.4,
      "reasoning": true,
      "reasoning_options": [{ "type": "effort", "values": ["low", "medium", "high", "xhigh", "max"] }],
      "limit": { "context": 1000000, "output": 128000 },
      "modalities": { "input": ["text", "image", "pdf"], "output": ["text"] },
      "cost": { "input": 4, "output": 20, "cache_read": 0.2, "cache_write": 5 }
    }
  }},
  "openrouter": { "models": {
    "anthropic/claude-opus-5.5": {
      "name": "Anthropic: Claude Opus 5.5", "int": 57.6, "reasoning": true,
      "reasoning_options": [{ "type": "effort", "values": ["none", "low", "medium", "high", "xhigh", "max"] }],
      "limit": { "context": 1000000, "output": 128000 },
      "modalities": { "input": ["text", "image"] },
      "cost": { "input": 5, "output": 25 }
    },
    "openai/gpt-oss-120b": { "name": "gpt-oss-120b", "limit": { "context": 131072 }, "cost": { "input": 0.1, "output": 0.5 } },
    "openai/gpt-oss-120b:free": { "name": "gpt-oss-120b (free)", "limit": { "context": 131072 }, "cost": { "input": 0, "output": 0 } }
  }},
  "smallgateway": { "models": {
    "claude-opus-5-5": {
      "name": "Claude Opus 5.5", "reasoning": false,
      "limit": { "context": 200000, "output": 64000 },
      "modalities": { "input": ["text"] }
    },
    "gpt-image-2": { "name": "GPT Image 2", "kind": "image", "limit": { "context": 0 } },
    "odd-row": { "limit": "not an object" }
  }},
  "$schema": "https://example.invalid/schema.json"
}"#;

fn index() -> ReferenceIndex {
    ReferenceIndex::parse(PAYLOAD.as_bytes()).expect("payload parses")
}

#[test]
fn hosts_fold_into_one_entry_by_majority() {
    let index = index();
    let found = index
        .resolve("bubna/anthropic/claude-opus-5-5")
        .expect("opus");
    let opus = found.entry;
    assert_eq!(opus.name.as_deref(), Some("Claude Opus 5.5"));
    // Two hosts say 1M / 128k, one caps it.
    assert_eq!(opus.context_window, Some(1_000_000));
    assert_eq!(opus.max_output, Some(128_000));
    assert!(opus.reasoning && opus.vision);
    // Both ladders fold to the same levels this client can send.
    assert_eq!(
        opus.efforts.as_deref(),
        Some(
            &[
                Effort::Low,
                Effort::Medium,
                Effort::High,
                Effort::XHigh,
                Effort::Max
            ][..]
        )
    );
    assert_eq!(opus.intelligence, Some(57.6));
    assert_eq!(opus.tokens_per_sec, Some(93.4));
    assert_eq!(opus.kind, None, "a chat model states no kind");
}

#[test]
fn prices_stay_with_the_host_that_published_them() {
    let index = index();
    let opus = index.resolve("claude-opus-5-5").expect("opus").entry;
    let anthropic = index.host("anthropic").expect("host");
    let openrouter = index.host("openrouter").expect("host");
    let small = index.host("smallgateway").expect("host");
    let price = opus.price_at(anthropic).expect("anthropic price");
    assert_eq!((price.input_per_m, price.output_per_m), (4.0, 20.0));
    assert_eq!(price.cache_read_per_m, Some(f64::from(0.2f32)));
    assert_eq!(opus.price_at(openrouter).map(|p| p.input_per_m), Some(5.0));
    assert_eq!(opus.price_at(small), None, "no price published");
    // The plain row's price wins over its `:free` twin's.
    let oss = index.resolve("gpt-oss-120b").expect("oss").entry;
    assert_eq!(
        oss.price_at(openrouter).map(|p| p.input_per_m),
        Some(f64::from(0.1f32))
    );
}

#[test]
fn prompt_length_prices_come_from_tiers_and_the_legacy_200k_object() {
    let json = r#"{ "h": { "models": {
        "tiered": { "cost": { "input": 2, "output": 10, "cache_read": 0.1,
            "tiers": [{ "input": 4, "output": 15, "cache_read": 0.2, "tier": { "type": "context", "size": 272000 } }],
            "context_over_200k": { "input": 4, "output": 15, "cache_read": 0.2 } } },
        "legacy": { "cost": { "input": 3, "output": 15,
            "context_over_200k": { "input": 6, "output": 22.5 } } },
        "flat": { "cost": { "input": 1, "output": 2 } },
        "odd": { "cost": { "input": 1, "output": 2, "tiers": "none",
            "context_over_200k": { "input": 3 } } },
        "badtier": { "cost": { "input": 1, "output": 2, "tiers": [
            { "input": 2, "output": 3, "tier": { "type": "time", "size": 5 } },
            { "input": 2, "output": 3, "tier": { "type": "context", "size": 0 } },
            7,
            { "input": 9, "output": 9, "tier": { "type": "context", "size": 64000 } }] } }
    }}}"#;
    let index = ReferenceIndex::parse(json.as_bytes()).expect("parses");
    let host = index.host("h").expect("host");
    let price = |id: &str| {
        index
            .resolve(id)
            .expect(id)
            .entry
            .price_at(host)
            .expect("price")
    };

    let tiered = price("tiered");
    assert_eq!(
        tiered.steps.as_slice().len(),
        1,
        "the tier, not its 200k mirror"
    );
    let step = tiered.steps.as_slice()[0];
    assert_eq!(
        (step.above_input_tokens, step.input_per_m, step.output_per_m),
        (272_000, 4.0, 15.0)
    );
    assert_eq!(
        tiered.prices_at(272_001).cache_read_per_m,
        f64::from(0.2f32)
    );

    let legacy = price("legacy").steps;
    assert_eq!(legacy.as_slice().len(), 1);
    assert_eq!(legacy.as_slice()[0].above_input_tokens, 200_000);
    assert_eq!(legacy.as_slice()[0].output_per_m, 22.5);

    assert!(price("flat").steps.is_empty());
    // A step with no output price, or `tiers` of the wrong shape, is not a step.
    assert!(price("odd").steps.is_empty());
    let bad = price("badtier").steps;
    assert_eq!(bad.as_slice().len(), 1);
    assert_eq!(bad.as_slice()[0].above_input_tokens, 64_000);
}

#[test]
fn kinds_and_odd_rows() {
    let index = index();
    let image = index.resolve("gpt-image-2").expect("image").entry;
    assert_eq!(image.kind, Some(ModelKind::Image));
    assert_eq!(image.context_window, None, "a zero window is unknown");
    assert!(
        index.resolve("odd-row").is_none(),
        "a malformed row is skipped"
    );
    assert_eq!(index.host("$schema"), None, "a non-host key is skipped");
    assert_eq!(index.len(), 3, "the `:free` twin shares its plain key");
}

#[test]
fn mixed_and_null_capabilities_do_not_drop_a_valid_row() {
    let json = br#"{"host":{"models":{
        "mixed":{"reasoning_options":[{"type":"effort","values":[7,"high","low","high"]}],
                 "modalities":{"input":[false,"image"]}},
        "empty":{"reasoning_options":null,"modalities":null}
    }}}"#;
    let index = ReferenceIndex::parse(json).unwrap();
    let mixed = index.resolve("mixed").unwrap().entry;
    assert!(mixed.vision && mixed.reasoning);
    assert_eq!(
        mixed.efforts.as_deref(),
        Some([Effort::Low, Effort::High].as_slice())
    );
    let empty = index.resolve("empty").unwrap().entry;
    assert!(!empty.vision && !empty.reasoning);
}

#[test]
fn decompressed_limit_includes_trailing_whitespace() {
    let json = b"{\"h\":{\"models\":{}}} ";
    assert!(super::super::parse_compressed(json.as_slice(), json.len()).is_ok());
    assert!(matches!(
        super::super::parse_compressed(json.as_slice(), json.len() - 1),
        Err(super::super::ReferenceError::TooLarge(_))
    ));
}

#[test]
fn a_zstd_blob_and_plain_json_both_parse() {
    let blob = include_bytes!("testdata/sample.json.zst");
    let index = super::super::parse_blob(blob).expect("zstd decodes");
    let opus = index.resolve("claude-opus-5-5").expect("opus").entry;
    assert_eq!(opus.context_window, Some(1_000_000));
    let plain = super::super::parse_blob(PAYLOAD.as_bytes()).expect("plain json");
    assert_eq!(
        plain,
        ReferenceIndex::parse(PAYLOAD.as_bytes()).expect("parses")
    );
    assert!(super::super::parse_blob(&[0x28, 0xb5, 0x2f, 0xfd, 0, 0]).is_err());
}

#[test]
fn reference_api_price_resolves_subscriptions_and_excludes_local_and_unknown_models() {
    let json = r#"{
      "anthropic": { "models": {
        "claude-opus-5-5": { "cost": { "input": 4, "output": 20, "cache_read": 0.4 } }
      }},
      "alibaba": { "models": {
        "qwen3.5-plus": { "cost": { "input": 0.8, "output": 2.4 } }
      }},
      "openrouter": { "models": {
        "anthropic/claude-opus-5.5": { "cost": { "input": 5, "output": 25 } }
      }}
    }"#;
    let index = ReferenceIndex::parse(json.as_bytes()).expect("parses");

    assert_eq!(
        index
            .reference_api_price("anthropic", "claude-opus-5-5")
            .map(|p| p.input_per_m),
        Some(4.0)
    );
    assert_eq!(
        index
            .reference_api_price("claude-sub", "claude-opus-5-5")
            .map(|p| p.input_per_m),
        Some(4.0)
    );
    assert_eq!(
        index
            .reference_api_price("qwen-sub", "qwen3.5-plus")
            .map(|p| p.input_per_m),
        Some(f64::from(0.8_f32))
    );
    assert_eq!(
        index
            .reference_api_price("devin", "claude-opus-5-5")
            .map(|p| p.input_per_m),
        Some(4.0)
    );
    // Proprietary model absent from catalog stays genuinely unpriced.
    assert_eq!(index.reference_api_price("devin", "swe-2-1"), None);
    // Local providers are never billed or estimated on API pricing.
    assert_eq!(index.reference_api_price("ollama", "claude-opus-5-5"), None);
    assert_eq!(
        index.reference_api_price("lmstudio", "claude-opus-5-5"),
        None
    );
}
