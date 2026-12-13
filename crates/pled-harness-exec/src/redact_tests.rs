use super::*;

const KEY: &str = "sk-test-0123456789abcdef";

fn set(entries: &[(&str, &str)]) -> SecretSet {
    SecretSet::new(
        entries
            .iter()
            .map(|(what, value)| (what.to_string(), value.to_string())),
    )
}

#[test]
fn every_occurrence_becomes_the_label() {
    let secrets = set(&[("bubna api key", KEY)]);
    let text = format!("api_key = \"{KEY}\"\nagain {KEY}");
    assert_eq!(
        secrets.redact(&text),
        "api_key = \"[redacted: bubna api key]\"\nagain [redacted: bubna api key]"
    );
}

#[test]
fn text_without_a_value_is_borrowed() {
    let secrets = set(&[("bubna api key", KEY)]);
    assert!(matches!(secrets.redact("nothing here"), Cow::Borrowed(_)));
    assert!(matches!(
        SecretSet::default().redact("anything"),
        Cow::Borrowed(_)
    ));
}

#[test]
fn values_shorter_than_the_minimum_are_ignored() {
    let secrets = set(&[("short", "1234567"), ("blank", "        ")]);
    assert!(secrets.is_empty());
    assert_eq!(secrets.redact("1234567 stays"), "1234567 stays");
    // Exactly the minimum counts.
    let secrets = set(&[("eight", "12345678")]);
    assert_eq!(secrets.redact("x12345678x"), "x[redacted: eight]x");
}

#[test]
fn values_are_trimmed_deduped_and_longest_wins() {
    let secrets = set(&[
        ("first", &format!("  {KEY}\n")),
        ("second", KEY),
        ("longer", &format!("{KEY}-rotated")),
    ]);
    assert_eq!(secrets.len(), 2);
    assert_eq!(
        secrets.redact(&format!("{KEY}-rotated {KEY}")),
        "[redacted: longer] [redacted: first]"
    );
}

#[test]
fn oversized_values_and_the_overflow_are_dropped() {
    let huge = "x".repeat(MAX_SECRET_BYTES + 1);
    let many = (0..MAX_SECRETS + 5).map(|i| (format!("s{i}"), format!("secret-value-{i:04}")));
    let secrets = SecretSet::new(many.chain([("huge".to_string(), huge)]));
    assert_eq!(secrets.len(), MAX_SECRETS);
}

#[test]
fn utf8_text_stays_valid() {
    let secrets = set(&[("ключ", "пароль-секрет")]);
    assert_eq!(
        secrets.redact("до пароль-секрет после"),
        "до [redacted: ключ] после"
    );
}

/// Feed `chunks` through one stream and return everything it passed on.
fn stream(secrets: &SecretSet, chunks: &[&[u8]]) -> String {
    let mut redactor = StreamRedactor::default();
    let mut out = Vec::new();
    for chunk in chunks {
        out.extend_from_slice(&redactor.push(secrets, chunk));
    }
    out.extend_from_slice(&redactor.finish());
    String::from_utf8(out).expect("utf8")
}

#[test]
fn a_value_split_across_chunks_is_still_redacted() {
    let secrets = set(&[("bubna api key", KEY)]);
    let line = format!("api_key = \"{KEY}\"\n");
    let bytes = line.as_bytes();
    for cut in 0..=bytes.len() {
        let (a, b) = bytes.split_at(cut);
        assert_eq!(
            stream(&secrets, &[a, b]),
            "api_key = \"[redacted: bubna api key]\"\n",
            "cut at {cut}"
        );
    }
    // One byte at a time.
    let singles: Vec<&[u8]> = bytes.chunks(1).collect();
    assert_eq!(
        stream(&secrets, &singles),
        "api_key = \"[redacted: bubna api key]\"\n"
    );
}

#[test]
fn only_a_possible_value_start_is_held_back() {
    let secrets = set(&[("bubna api key", KEY)]);
    let mut redactor = StreamRedactor::default();
    // Nothing here can begin the key: passed on at once.
    assert_eq!(&*redactor.push(&secrets, b"progress 42%"), b"progress 42%");
    // `sk-te` may: held until the next chunk decides it.
    assert_eq!(&*redactor.push(&secrets, b" sk-te"), b" ");
    assert_eq!(&*redactor.push(&secrets, b"a\n"), b"sk-tea\n");
    assert!(redactor.finish().is_empty());
}

#[test]
fn no_secrets_pass_chunks_through_borrowed() {
    let mut redactor = StreamRedactor::default();
    let secrets = SecretSet::default();
    assert!(matches!(
        redactor.push(&secrets, b"plain output\n"),
        Cow::Borrowed(_)
    ));
}

#[test]
fn the_shared_handle_swaps_sets() {
    let redactor = Redactor::default();
    let text = format!("token {KEY}");
    assert_eq!(redactor.current().redact(&text), text);
    redactor.clone().set(set(&[("openai access token", KEY)]));
    assert_eq!(
        redactor.current().redact_owned(text),
        "token [redacted: openai access token]"
    );
    assert!(!format!("{redactor:?}").contains(KEY));
}

#[test]
fn a_label_is_found_in_text_that_quotes_it() {
    let secrets = set(&[("bubna api key", KEY)]);
    assert_eq!(
        secrets.label_in("api_key = \"[redacted: bubna api key]\""),
        Some("[redacted: bubna api key]")
    );
    assert_eq!(secrets.label_in("[redacted: other]"), None);
    assert_eq!(
        SecretSet::default().label_in("[redacted: bubna api key]"),
        None
    );
}
