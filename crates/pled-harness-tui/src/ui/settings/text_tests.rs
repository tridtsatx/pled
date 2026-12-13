use pled_harness_config::registry;
use pled_harness_types::Config;

use super::{default, value};

fn entry(key: &str) -> &'static registry::SettingEntry {
    registry::find_entry(key).expect("a profile row")
}

#[test]
fn profile_values_show_their_labels_not_the_enum_strings() {
    let config = Config::default();
    assert_eq!(
        value(entry("profiles.frontier.pruning"), &config),
        "model marks, harness applies"
    );
    assert_eq!(
        value(entry("profiles.standard.edit"), &config),
        "str_replace, then whole file"
    );
    assert_eq!(
        default(entry("profiles.nano.default_effort")),
        value(entry("profiles.nano.default_effort"), &config)
    );
    assert_eq!(value(entry("profiles.frontier.prompt"), &config), "full");
}
