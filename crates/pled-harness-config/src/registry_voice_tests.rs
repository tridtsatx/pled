use pled_harness_types::{Config, VoiceInputMode, VoiceTransportMode};

use super::{ENTRIES, apply, read};
use crate::registry::{find_entry, validate_candidate};

#[test]
fn voice_entries_round_trip_and_validate_bounds() {
    let mut cfg = Config::default();
    assert_eq!(read(&cfg, "voice.model").as_deref(), Some(""));
    assert_eq!(read(&cfg, "voice.input_mode").as_deref(), Some("both"));
    assert_eq!(read(&cfg, "voice.transport").as_deref(), Some("auto"));
    assert_eq!(read(&cfg, "voice.auto_send").as_deref(), Some("false"));
    assert_eq!(
        read(&cfg, "voice.max_duration_secs").as_deref(),
        Some("120")
    );

    assert!(apply(
        &mut cfg,
        "voice.model",
        &toml::Value::String("deepgram/nova-3".to_string())
    ));
    assert_eq!(cfg.voice.model.as_deref(), Some("deepgram/nova-3"));

    assert!(apply(
        &mut cfg,
        "voice.input_mode",
        &toml::Value::String("hold".to_string())
    ));
    assert_eq!(cfg.voice.input_mode, VoiceInputMode::Hold);

    assert!(apply(
        &mut cfg,
        "voice.transport",
        &toml::Value::String("streaming".to_string())
    ));
    assert_eq!(cfg.voice.transport, VoiceTransportMode::Streaming);

    assert!(apply(
        &mut cfg,
        "voice.auto_send",
        &toml::Value::Boolean(true)
    ));
    assert!(cfg.voice.auto_send);

    assert!(apply(
        &mut cfg,
        "voice.max_duration_secs",
        &toml::Value::Integer(45)
    ));
    assert_eq!(cfg.voice.max_duration_secs, 45);

    let entry = find_entry("voice.max_duration_secs").expect("entry");
    assert!(validate_candidate(entry, "4").is_err());
    assert!(validate_candidate(entry, "301").is_err());
    assert!(validate_candidate(entry, "300").is_ok());
    assert!(validate_candidate(entry, "5").is_ok());

    for e in &ENTRIES {
        assert!(
            find_entry(e.dotted_key).is_some(),
            "missing {}",
            e.dotted_key
        );
    }
}
