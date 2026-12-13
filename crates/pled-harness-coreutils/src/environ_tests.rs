use chrono::FixedOffset;

use super::{Zone, var, vars, with_env, zone};

fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect()
}

#[test]
fn an_override_is_the_whole_environment_for_its_call() {
    let got = with_env(env(&[("X", "1")]), || (var("X"), var("PATH"), vars().len()));
    assert_eq!(got, (Some("1".to_string()), None, 1));
    assert_eq!(var("X_PLED_UNSET_IN_TESTS"), None);
}

#[test]
fn tz_takes_utc_and_fixed_offsets() {
    let east = |secs| Zone::Fixed(FixedOffset::east_opt(secs).unwrap());
    for (tz, want) in [
        ("UTC", east(0)),
        (":UTC", east(0)),
        ("UTC-3", east(3 * 3600)),
        ("GMT+5:30", east(-(5 * 3600 + 1800))),
        ("EST5", east(-5 * 3600)),
    ] {
        assert_eq!(with_env(env(&[("TZ", tz)]), zone).unwrap(), want, "{tz}");
    }
    assert!(with_env(env(&[("TZ", "Europe/Berlin")]), zone).is_err());
}
