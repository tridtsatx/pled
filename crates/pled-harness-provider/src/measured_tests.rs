use pled_harness_types::{ModelInfo, ModelRoute};

use super::*;

fn row(provider: &str, model: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, model),
        ..ModelInfo::default()
    }
}

#[test]
fn apply_fills_known_routes_only() {
    let speeds = MeasuredSpeeds::default();
    speeds.set("openai", "gpt-x", 85.0);
    speeds.set("openai", "bad", f32::NAN);
    let mut models = vec![row("openai", "gpt-x"), row("openai", "other")];
    speeds.apply(&mut models);
    assert_eq!(models[0].measured_tps, Some(85.0));
    assert_eq!(models[1].measured_tps, None);
    assert_eq!(speeds.get("openai", "bad"), None);
}

#[test]
fn the_map_is_capped_but_known_routes_still_update() {
    let speeds = MeasuredSpeeds::default();
    for i in 0..MAX_ENTRIES {
        speeds.set("p", &format!("m{i}"), 1.0);
    }
    speeds.set("p", "overflow", 2.0);
    assert_eq!(speeds.get("p", "overflow"), None);
    speeds.set("p", "m0", 3.0);
    assert_eq!(speeds.get("p", "m0"), Some(3.0));
}
