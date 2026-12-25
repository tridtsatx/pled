use pled_harness_types::{AuthState, Effort, ProviderAuthInfo};

use super::*;

const GOOD: &str = "sk-good-0123456789abcd";
const BAD: &str = "sk-bad-0123456789abcdef";

fn bundle() -> Bundle {
    Bundle::parse(&format!(
        r#"version = 1
[[providers]]
id = "opencode-go"
api_key = "{GOOD}"
[[providers]]
id = "openrouter"
api_key = "{BAD}"
[defaults]
model = "opencode-go/kimi-k2.5"
effort = "high"
[ui]
theme = "pled-light"
show_thinking = true
"#
    ))
    .unwrap()
}

fn auth_status(id: &str, active: &str) -> Reply {
    Reply::AuthStatus {
        providers: vec![ProviderAuthInfo {
            id: id.into(),
            display_name: id.into(),
            auth_kind: "api_key".into(),
            detail: String::new(),
            recommended: false,
            state: AuthState::Configured,
            accounts: vec![active.into()],
            active: Some(active.into()),
        }],
    }
}

/// A daemon that stores `GOOD` and rejects everything else with a message that
/// (wrongly) echoes the key, recording every request.
async fn run(
    bundle: &Bundle,
    paths: &Paths,
    choices: ApplyChoices,
) -> (Vec<ItemReport>, Vec<Request>) {
    let mut sent = Vec::new();
    let reports = apply(bundle, paths, choices, |request: Request| {
        sent.push(request.clone());
        let res = match request {
            Request::SetApiKey { provider, key, .. } if key == GOOD => {
                Ok(auth_status(&provider, "opencode-go-api-key-2"))
            }
            Request::SetApiKey { key, .. } => Ok(Reply::Error {
                message: format!("API key validation failed: 401 for {key}"),
            }),
            other => Err(format!("unexpected request {}", other.name())),
        };
        std::future::ready(res)
    })
    .await;
    (reports, sent)
}

fn find<'a>(reports: &'a [ItemReport], item: &str) -> &'a ItemReport {
    reports
        .iter()
        .find(|r| r.item == item)
        .unwrap_or_else(|| panic!("no report for {item}: {reports:#?}"))
}

#[tokio::test]
async fn keys_go_through_the_daemon_as_new_accounts_and_failures_stay_local() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    let (reports, sent) = run(&bundle(), &paths, ApplyChoices::default()).await;

    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|r| matches!(
        r,
        Request::SetApiKey {
            new_account: true,
            ..
        }
    )));

    let good = find(
        &reports,
        &t!("cli-setup-item-api-key", name = "OpenCode Go"),
    );
    assert_eq!(good.outcome, Outcome::Applied);
    assert_eq!(good.detail, "active account opencode-go-api-key-2");

    let bad = find(&reports, &t!("cli-setup-item-api-key", name = "OpenRouter"));
    assert_eq!(bad.outcome, Outcome::Failed);
    assert!(bad.detail.contains("401"), "{}", bad.detail);
    assert!(!bad.detail.contains(BAD), "key leaked: {}", bad.detail);

    // The failure did not stop the defaults and UI from applying.
    let prefs = pled_harness_config::load_prefs(&paths);
    assert_eq!(prefs.model.as_deref(), Some("opencode-go/kimi-k2.5"));
    assert_eq!(prefs.effort, Some(Effort::High));
    assert_eq!(
        find(&reports, &t!("cli-setup-item-default-model")).outcome,
        Outcome::Applied
    );
    let config = pled_harness_config::load(&paths).unwrap();
    assert_eq!(config.gui.theme.as_deref(), Some("pled-light"));
    assert!(config.ui.show_thinking);
    assert_eq!(
        find(&reports, &t!("cli-setup-item-theme")).outcome,
        Outcome::Applied
    );

    let report = render_report(&reports);
    let en = pled_harness_i18n::Localizer::builtin();
    let applied = en.get("cli-setup-outcome-applied", &[]).expect("applied");
    let failed = en.get("cli-setup-outcome-failed", &[]).expect("failed");
    assert!(
        report.contains(&format!("  {applied:<8} API key OpenCode Go: ")),
        "{report}"
    );
    assert!(
        report.contains(&format!("  {failed:<8} API key OpenRouter: ")),
        "{report}"
    );
    assert!(!report.contains(GOOD) && !report.contains(BAD), "{report}");
}

#[tokio::test]
async fn a_declined_or_broken_default_keeps_the_current_one() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    let mine = pled_harness_config::Prefs {
        model: Some("zai/glm-5".into()),
        effort: Some(Effort::Low),
        ..Default::default()
    };
    pled_harness_config::save_prefs(&paths, &mine).unwrap();

    let (reports, _) = run(
        &bundle(),
        &paths,
        ApplyChoices {
            replace_model: false,
            replace_allowlist: true,
        },
    )
    .await;
    assert_eq!(
        find(&reports, &t!("cli-setup-item-default-model")).outcome,
        Outcome::Skipped
    );
    assert_eq!(
        find(&reports, &t!("cli-setup-item-default-effort")).outcome,
        Outcome::Skipped
    );
    assert_eq!(pled_harness_config::load_prefs(&paths), mine);

    // A route whose key failed is skipped even when replacing was allowed.
    let mut broken = bundle();
    broken.defaults.as_mut().unwrap().model = Some("openrouter/x-ai/grok-5".into());
    let (reports, _) = run(&broken, &paths, ApplyChoices::default()).await;
    let model = find(&reports, &t!("cli-setup-item-default-model"));
    assert_eq!(model.outcome, Outcome::Skipped);
    assert!(
        model.detail.contains("API key was not stored"),
        "{}",
        model.detail
    );
    assert_eq!(pled_harness_config::load_prefs(&paths), mine);
}

#[test]
fn only_a_different_current_model_is_a_conflict() {
    let bundle = bundle();
    assert_eq!(
        model_conflict(&bundle, Some("zai/glm-5")),
        Some("zai/glm-5")
    );
    assert_eq!(model_conflict(&bundle, Some("opencode-go/kimi-k2.5")), None);
    assert_eq!(model_conflict(&bundle, None), None);
    let no_model = Bundle {
        defaults: None,
        ..bundle
    };
    assert_eq!(model_conflict(&no_model, Some("zai/glm-5")), None);
}

#[tokio::test]
async fn devin_and_allowlist_apply_with_region_block_warning_and_conflict_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    let token = "devin-session-token$abcdef0123456789";
    let devin_bundle = Bundle::parse(&format!(
        r#"version = 1
[[providers]]
id = "devin"
api_key = "{token}"
[providers.extra]
api_server_url = "https://server.codeium.com"
[defaults]
model = "devin/swe-2-1"
[models]
allowed = ["devin/swe-2-1"]
"#
    ))
    .unwrap();

    let mut sent = Vec::new();
    let reports = apply(
        &devin_bundle,
        &paths,
        ApplyChoices::default(),
        |request: Request| {
            sent.push(request.clone());
            std::future::ready(Ok(Reply::AuthStatus {
                providers: vec![ProviderAuthInfo {
                    id: "devin".into(),
                    display_name: "Devin".into(),
                    auth_kind: "oauth".into(),
                    detail: String::new(),
                    recommended: false,
                    state: AuthState::NeedsAttention {
                        reason:
                            "stored, but Devin is not reachable from this network — set a proxy"
                                .into(),
                    },
                    accounts: vec!["devin-1".into()],
                    active: Some("devin-1".into()),
                }],
            }))
        },
    )
    .await;

    assert_eq!(sent.len(), 1);
    match &sent[0] {
        Request::SetApiKey {
            provider,
            key,
            new_account,
            extra,
        } => {
            assert_eq!(provider, "devin");
            assert_eq!(key, token);
            assert!(*new_account);
            assert_eq!(
                extra.get("api_server_url").map(String::as_str),
                Some("https://server.codeium.com")
            );
        }
        other => panic!("expected SetApiKey, got {other:?}"),
    }

    let devin = find(&reports, &t!("cli-setup-item-devin-account"));
    assert_eq!(devin.outcome, Outcome::Applied);
    assert!(devin.detail.contains("devin-1"), "{}", devin.detail);
    assert!(
        devin.detail.contains("not reachable from this network"),
        "{}",
        devin.detail
    );

    // Region-blocked Devin still counts as applied, so default model and allowlist apply too.
    assert_eq!(
        find(&reports, &t!("cli-setup-item-default-model")).outcome,
        Outcome::Applied
    );
    assert_eq!(
        find(&reports, &t!("cli-setup-item-allowed-models")).outcome,
        Outcome::Applied
    );
    let config = pled_harness_config::load(&paths).unwrap();
    assert_eq!(config.provider.allowed_models, vec!["devin/swe-2-1"]);

    // Existing different allowlist is a conflict; declining keeps it.
    let other_bundle = Bundle::parse(
        r#"version = 1
[models]
allowed = ["opencode-go/*"]
"#,
    )
    .unwrap();
    assert_eq!(
        allowlist_conflict(&other_bundle, &config.provider.allowed_models),
        Some(&["devin/swe-2-1".to_owned()][..])
    );
    assert_eq!(
        allowlist_conflict(&devin_bundle, &config.provider.allowed_models),
        None
    );
    assert_eq!(allowlist_conflict(&other_bundle, &[]), None);

    let reports = apply(
        &other_bundle,
        &paths,
        ApplyChoices {
            replace_model: true,
            replace_allowlist: false,
        },
        |_| std::future::ready(Err("should not call daemon".into())),
    )
    .await;
    assert_eq!(
        find(&reports, &t!("cli-setup-item-allowed-models")).outcome,
        Outcome::Skipped
    );
    let config = pled_harness_config::load(&paths).unwrap();
    assert_eq!(config.provider.allowed_models, vec!["devin/swe-2-1"]);
}

#[tokio::test]
async fn beginner_mode_applies_from_setup_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    let bundle = Bundle::parse("version = 1\n[ui]\nbeginner_mode = true\n").unwrap();
    let reports = apply(&bundle, &paths, ApplyChoices::default(), |_| {
        std::future::ready(Err("should not call daemon".into()))
    })
    .await;
    assert_eq!(
        find(&reports, &t!("cli-setup-item-beginner-mode")).outcome,
        Outcome::Applied
    );
    let config = pled_harness_config::load(&paths).unwrap();
    assert!(config.ui.beginner_mode);
}
