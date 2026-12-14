use super::*;

#[test]
fn text_concat_and_tool_uses() {
    let msg = Message::new(
        Role::Assistant,
        vec![
            ContentBlock::Text { text: "a".into() },
            ContentBlock::ToolUse {
                id: CallId::new("c1"),
                name: "read".into(),
                input: serde_json::json!({"path": "x"}),
            },
            ContentBlock::Text { text: "b".into() },
        ],
    );
    assert_eq!(msg.text(), "a\nb");
    assert_eq!(msg.tool_uses().count(), 1);
    assert!(msg.has_tool_uses());
}

#[test]
fn truncation_keeps_head_and_tail() {
    let text: String = (0..1000)
        .map(|i| char::from(b'a' + (i % 26) as u8))
        .collect();
    let cut = truncate_head_tail(&text, 300);
    assert!(cut.starts_with("abcdefghij"));
    assert!(cut.contains("characters truncated"));
    assert!(cut.chars().count() < 400);
    assert_eq!(truncate_head_tail("short", 300), "short");
}

/// A text of `n` distinct chars, so head and tail are recognisable.
fn ramp(n: usize) -> String {
    (0..n).map(|i| char::from(b'a' + (i % 26) as u8)).collect()
}

#[test]
fn zero_cap_yields_nothing() {
    assert_eq!(truncate_head_tail(&ramp(500), 0), "");
    assert_eq!(truncate_head_tail("", 0), "");
}

#[test]
fn one_cap_keeps_exactly_one_char() {
    // At cap 1 the 2/3 – 1/3 split gives head 0 / tail 1, so what survives
    // is the last character — and a char boundary, not a byte one.
    let text = ramp(500);
    assert_eq!(truncate_head_tail(&text, 1), "f");
    assert_eq!(truncate_head_tail("Привет", 1), "т");
    assert_eq!(truncate_head_tail(&ramp(1), 1), "a");
}

#[test]
fn below_marker_threshold_cuts_without_a_marker() {
    let text = ramp(500);
    for cap in [1usize, 2, 31, 62, 63] {
        let cut = truncate_head_tail(&text, cap);
        assert!(
            !cut.contains("truncated"),
            "cap {cap} must not carry a marker, got {cut:?}"
        );
        assert_eq!(cut.chars().count(), cap, "cap {cap} was not honoured");
    }
}

#[test]
fn at_marker_threshold_carries_the_marker() {
    let text = ramp(500);
    let cut = truncate_head_tail(&text, 64);
    assert!(cut.contains("characters truncated"));
    let head_len = 64 * 2 / 3;
    let tail_len = 64 - head_len;
    assert!(cut.starts_with(&ramp(text.len())[..head_len]));
    assert!(cut.ends_with(&ramp(text.len())[text.len() - tail_len..]));
    // Payload is exactly `cap` chars; the marker is extra, never carved out
    // of the budget.
    let payload: usize = cut.split("\n\n[... ").next().unwrap().chars().count()
        + cut.rsplit_once(" ...]\n\n").unwrap().1.chars().count();
    assert_eq!(payload, 64);
}

#[test]
fn sixty_five_is_still_head_tail_with_marker() {
    let text = ramp(500);
    let cut = truncate_head_tail(&text, 65);
    assert!(cut.contains("characters truncated"));
    assert!(cut.chars().count() > 65);
    assert!(cut.chars().count() < 65 + 64);
}

#[test]
fn text_shorter_than_cap_is_untouched() {
    assert_eq!(truncate_head_tail("short", 300), "short");
    // Exactly `cap` is not truncation either.
    let exact = ramp(64);
    assert_eq!(truncate_head_tail(&exact, 64), exact);
}

#[test]
fn marker_names_the_dropped_character_count() {
    let text = ramp(1000);
    let cap = 300;
    let cut = truncate_head_tail(&text, cap);
    let dropped = 1000 - cap;
    assert!(
        cut.contains(&format!("[... {dropped} characters truncated ...]")),
        "marker must name {dropped}, got {cut:?}"
    );
}

#[test]
fn truncation_never_splits_a_multibyte_char() {
    // Кириллица (2 bytes) and emoji (4 bytes): a byte-wise cut would panic or
    // produce replacement characters here.
    let text: String = (0..300)
        .map(|i| if i % 2 == 0 { 'я' } else { '🎉' })
        .collect();
    for cap in 0..200 {
        let cut = truncate_head_tail(&text, cap);
        // A valid `String` proves no byte was cut mid-char; re-encoding to
        // bytes and back catches a lossy replacement character too.
        assert_eq!(
            String::from_utf8(cut.clone().into_bytes()).expect("valid utf-8"),
            cut
        );
        assert!(!cut.contains('\u{fffd}'), "cap {cap} produced a lossy char");
        if cap > 0 && cap < 64 {
            assert_eq!(cut.chars().count(), cap, "cap {cap} was not honoured");
        }
        assert!(cut.chars().count() <= cap + 64 || cap == 0);
    }
}

#[test]
fn serde_shape() {
    let msg = Message::tool_result(CallId::new("c1"), "ok", false);
    let json = serde_json::to_value(&msg).unwrap();
    assert_eq!(json["role"], "tool");
    assert_eq!(json["content"][0]["type"], "tool_result");
    assert_eq!(json["content"][0]["call_id"], "c1");
}

#[test]
fn image_block_serde_roundtrip() {
    let block = ContentBlock::Image {
        source: ImageSource::Path(std::path::PathBuf::from("/tmp/img-1.png")),
    };
    let json = serde_json::to_value(&block).unwrap();
    assert_eq!(json["type"], "image");
    assert_eq!(json["source"]["path"], "/tmp/img-1.png");
    let back: ContentBlock = serde_json::from_value(json).unwrap();
    assert_eq!(back, block);

    let block = ContentBlock::Image {
        source: ImageSource::Bytes {
            mime: "image/png".into(),
            data: vec![1, 2, 3],
        },
    };
    let json = serde_json::to_value(&block).unwrap();
    assert_eq!(json["source"]["bytes"]["mime"], "image/png");
    let back: ContentBlock = serde_json::from_value(json).unwrap();
    assert_eq!(back, block);
}

#[test]
fn image_source_placeholder() {
    assert_eq!(
        ImageSource::Path(std::path::PathBuf::from("shots/a.png")).placeholder(),
        "[image file: shots/a.png]"
    );
    assert_eq!(
        ImageSource::Bytes {
            mime: "image/png".into(),
            data: vec![0; 42],
        }
        .placeholder(),
        "[image: image/png, 42 bytes]"
    );
}

#[test]
fn image_char_len_is_a_fixed_estimate() {
    // A vision model charges ≈1500 tokens per image; the serialized byte
    // length must not count against the window estimate.
    let msg = Message::new(
        Role::User,
        vec![ContentBlock::Image {
            source: ImageSource::Bytes {
                mime: "image/png".into(),
                data: vec![0; 1_000_000],
            },
        }],
    );
    assert_eq!(msg.char_len(), IMAGE_ESTIMATE_CHARS);
    assert_eq!(msg.estimate_tokens(), 1500);
}
