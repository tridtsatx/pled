use super::super::logic::{CatalogSnapshot, ProviderEntry};
use super::super::types::ModelScope;
use super::{
    CompactScopeItem, ProviderListItem, compact_scope_items, detail_pane_width,
    provider_list_items, scopes_sidebar_fits,
};

fn provider(id: &str, signed_in: bool) -> ProviderEntry {
    ProviderEntry {
        id: id.to_owned(),
        display_name: id.to_uppercase(),
        auth_kind: "api_key".to_owned(),
        auth_label: String::new(),
        signed_in,
        needs_attention: false,
        is_local: false,
        is_transport: false,
        in_catalog: true,
        model_count: 1,
        icon: None,
    }
}

fn listed_ids(providers: &[ProviderEntry]) -> Vec<Option<String>> {
    provider_list_items(providers)
        .into_iter()
        .map(|item| match item {
            ProviderListItem::Provider(p) => Some(p.id.clone()),
            ProviderListItem::AddProvider => None,
        })
        .collect()
}

#[test]
fn provider_list_keeps_only_usable_catalogued_providers_then_add_entry() {
    let mut cli = provider("claude-sub", false);
    cli.auth_kind = "external_cli".to_owned();
    cli.is_transport = true;
    let mut stale = provider("zai", false);
    stale.needs_attention = true;
    let mut no_models = provider("lmstudio", true);
    no_models.in_catalog = false;
    let providers = vec![
        provider("openai", true),
        cli,
        provider("google", false),
        stale,
        no_models,
        provider("ollama", true),
    ];

    assert_eq!(
        listed_ids(&providers),
        vec![Some("openai".to_owned()), Some("ollama".to_owned()), None]
    );
    // The "+ Add provider" chip's text comes from Fluent, not a local constant.
    assert_eq!(
        pled_harness_i18n::Localizer::builtin()
            .get("overlay-models-scope-add-provider", &[])
            .as_deref(),
        Some("Add provider")
    );
}

#[test]
fn provider_list_order_is_stable_when_a_status_arrives() {
    // Catalog order; the CLI provider's status is unknown at first (not usable).
    let mut providers = vec![
        provider("anthropic", true),
        provider("claude-sub", false),
        provider("openai", true),
    ];
    assert_eq!(
        listed_ids(&providers),
        vec![
            Some("anthropic".to_owned()),
            Some("openai".to_owned()),
            None
        ]
    );

    // The probe reports it signed in: it is inserted in place, nothing else moves.
    providers[1].signed_in = true;
    assert_eq!(
        listed_ids(&providers),
        vec![
            Some("anthropic".to_owned()),
            Some("claude-sub".to_owned()),
            Some("openai".to_owned()),
            None
        ]
    );

    // An empty catalog still offers the Add entry.
    assert_eq!(listed_ids(&[]), vec![None]);
}

#[test]
fn compact_row_matches_the_sidebar_list() {
    let mut cli = provider("devin", false);
    cli.auth_kind = "external_cli".to_owned();
    let snapshot = CatalogSnapshot {
        providers: vec![
            provider("ollama", true),
            provider("openai", false),
            cli,
            provider("zai", true),
        ],
        ..CatalogSnapshot::default()
    };

    let scope = |scope: ModelScope, label: &str| CompactScopeItem::Scope {
        scope,
        label: label.to_owned(),
    };
    assert_eq!(
        compact_scope_items(&snapshot),
        vec![
            scope(ModelScope::Recent, "Recent"),
            scope(ModelScope::Favourites, "Favourites"),
            scope(ModelScope::All, "All"),
            scope(ModelScope::Provider("ollama".to_owned()), "OLLAMA"),
            scope(ModelScope::Provider("zai".to_owned()), "ZAI"),
            CompactScopeItem::AddProvider,
        ]
    );
}

#[test]
fn wide_scopes_layout_is_used_whenever_it_fits() {
    assert!(scopes_sidebar_fits(1920.0));
    assert!(scopes_sidebar_fits(1100.0));
    // 1000 px: modal 968 >= 236 + 380 + 340.
    assert!(scopes_sidebar_fits(1000.0));
    assert!(!scopes_sidebar_fits(980.0));
    assert!(!scopes_sidebar_fits(800.0));
    assert_eq!(detail_pane_width(859.0), 290.0);
    assert_eq!(detail_pane_width(860.0), 340.0);
}
