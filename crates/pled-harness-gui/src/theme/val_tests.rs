use super::*;
use toml_edit::Value;

fn value(text: &str) -> Value {
    format!("v = {text}")
        .parse::<toml_edit::DocumentMut>()
        .expect("valid toml")["v"]
        .as_value()
        .expect("a value")
        .clone()
}

#[test]
fn colors_format_as_rrggbb_and_rrggbbaa() {
    let opaque = parse_hex_color("#1a2b3c").expect("valid");
    assert_eq!(format_color(opaque), "\"#1a2b3c\"");
    let translucent = parse_hex_color("#1a2b3c80").expect("valid");
    assert_eq!(format_color(translucent), "\"#1a2b3c80\"");
}

#[test]
fn numbers_print_short_and_stay_valid_toml() {
    assert_eq!(format_val(&Val::Px(px(3.0))), "3");
    assert_eq!(format_val(&Val::Px(px(12.5))), "12.5");
    assert_eq!(format_val(&Val::Num(1.0)), "1");
    assert_eq!(format_val(&Val::Px(px(0.07))), "0.07");
    assert_eq!(
        format_val(&Val::Font(SharedString::from("IBM Plex Sans"))),
        "\"IBM Plex Sans\""
    );
}

#[test]
fn parse_accepts_integers_and_floats_for_pixels() {
    assert_eq!(parse_val(Kind::Px, &value("4")), Ok(Val::Px(px(4.0))));
    assert_eq!(parse_val(Kind::Px, &value("4.5")), Ok(Val::Px(px(4.5))));
}

#[test]
fn parse_rejects_wrong_types_and_ranges_with_a_reason() {
    let negative = parse_val(Kind::Px, &value("-1")).expect_err("negative pixels");
    assert!(negative.contains("out of range"), "{negative}");
    let text = parse_val(Kind::Px, &value("\"wide\"")).expect_err("string for pixels");
    assert!(text.contains("number"), "{text}");
    let color = parse_val(Kind::Color, &value("\"#12\"")).expect_err("short color");
    assert!(color.contains("#rrggbb"), "{color}");
    let number = parse_val(Kind::Color, &value("5")).expect_err("number for color");
    assert!(number.contains("color string"), "{number}");
    let font = parse_val(Kind::Font, &value("\"  \"")).expect_err("blank font");
    assert!(font.contains("font family"), "{font}");
}
