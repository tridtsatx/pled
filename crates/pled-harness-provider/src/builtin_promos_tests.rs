use super::*;

#[test]
fn the_table_is_valid_and_resolves_qwen_models_on_both_plans() {
    for entry in BUILTIN {
        let promo = lookup(entry.providers[0], entry.models[0]).expect("listed");
        assert!(promo.is_valid(), "{:?}", entry.models);
    }
    for provider in ["alibaba-token-plan", "alibaba-token-plan-cn"] {
        let flash = lookup(provider, "qwen3.8-flash").expect("flash");
        assert_eq!(flash.percent, 60);
        assert_eq!(flash.utc_offset_min, 480);
        assert_eq!(
            lookup(provider, "deepseek-v4.1-flash").map(|p| p.percent),
            Some(50)
        );
        assert!(lookup(provider, "qwen4-max").is_none());
    }
    assert!(
        lookup("openai", "qwen3.8-flash").is_none(),
        "another provider's model"
    );
}

#[test]
fn every_promo_names_a_model_the_plan_ships_and_every_source_a_provider() {
    for entry in BUILTIN {
        for provider in entry.providers {
            let builtin = crate::builtin::find_builtin(provider).expect("a builtin provider");
            for model in entry.models {
                assert!(
                    builtin.models.iter().any(|m| m.id == *model),
                    "{provider} does not list {model}"
                );
            }
        }
    }
    for source in SOURCES {
        for provider in source.providers {
            assert!(
                crate::builtin::find_builtin(provider).is_some(),
                "{provider}"
            );
        }
    }
}

#[test]
fn the_plan_lists_what_the_docs_page_lists() {
    // docs.qwencloud.com, Token Plan Individual: the chat models, 2026-12-09.
    let page = include_str!("../testdata/promo/qwen_token_plan_personal.md");
    let documented = [
        "auto",
        "qwen4-max",
        "qwen3.8-max",
        "qwen3.8-flash",
        "qwen3.7-max",
        "qwen3.7-plus",
        "qwen3.6-flash",
        "glm-5.4",
        "glm-5.3",
        "glm-5.2",
        "deepseek-v4-pro",
        "deepseek-v4-pro-0813",
        "deepseek-v4-flash-0731",
        "deepseek-v4.1-flash",
        "deepseek-v4.1-flash-1017",
    ];
    for provider in ["alibaba-token-plan", "alibaba-token-plan-cn"] {
        let ids: Vec<&str> = crate::builtin::find_builtin(provider)
            .expect("builtin")
            .models
            .iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, documented, "{provider}");
    }
    for id in documented {
        assert!(page.contains(&format!("| {id} ")), "the fixture lists {id}");
    }
}
