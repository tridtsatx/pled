//! A separate test process keeps language changes isolated from the unit tests.

use pled_harness_config::{ConfigIssueKind, parse_with_report, registry};

#[test]
fn sandbox_diagnostics_use_the_language_at_render_time() {
    pled_harness_i18n::set_language("en");
    let (config, report) =
        parse_with_report("[sandbox]\nnetwork_allow = ['good.test', '*.co.uk', 'other.test']")
            .unwrap();
    let invalid_host = registry::validate("sandbox.network_allow", "host:80").unwrap_err();
    let invalid_path = registry::validate("sandbox.allow_write", "relative/path").unwrap_err();
    let many = vec!["good.test"; 257].join(",");
    let too_many = registry::validate("sandbox.network_allow", &many).unwrap_err();
    assert!(config.sandbox.network_allow.is_empty());
    let issue = &report.issues[0];
    assert!(matches!(
        &issue.kind,
        ConfigIssueKind::Repaired { chosen: toml::Value::Array(items), .. } if items.is_empty()
    ));
    assert!(issue.to_string().contains("Invalid wildcard"));
    assert!(issue.to_string().contains("using []"));

    pled_harness_i18n::set_language("ru");
    let rendered = issue.to_string();
    assert!(rendered.contains("Недопустимый шаблон"), "{rendered}");
    assert!(rendered.contains("*.co.uk"), "{rendered}");
    assert!(rendered.contains("используется []"), "{rendered}");
    assert!(invalid_host.to_string().contains("Недопустимый хост"));
    assert!(invalid_path.to_string().contains("Недопустимый путь"));
    assert!(too_many.to_string().contains("Максимальное число записей"));
    assert!(!rendered.contains("Invalid wildcard"));
}
