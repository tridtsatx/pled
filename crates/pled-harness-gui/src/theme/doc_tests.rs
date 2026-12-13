use super::*;

fn invalid(source: &str) -> Vec<Diagnostic> {
    match parse_doc("t.toml", source) {
        Err(ThemeError::Invalid(diagnostics)) => diagnostics,
        other => panic!("expected an Invalid error, got {other:?}"),
    }
}

#[test]
fn parses_meta_and_assignments() {
    let doc = parse_doc(
        "t.toml",
        r##"
[meta]
name = "Soft"
appearance = "light"
extends = "graphite"
description = "rounded"

[colors]
bg = "#102030"

[shape]
radius_md = 8

[components.button]
radius = 10.5
"##,
    )
    .expect("valid theme");
    assert_eq!(doc.meta.name.as_deref(), Some("Soft"));
    assert_eq!(doc.meta.appearance, Some(ThemeMode::Light));
    assert_eq!(doc.meta.extends.as_deref(), Some("graphite"));
    let paths: Vec<_> = doc.assignments.iter().map(|a| a.token.path).collect();
    assert_eq!(
        paths,
        ["colors.bg", "shape.radius_md", "components.button.radius"]
    );
    assert!(doc.warnings.is_empty());
}

#[test]
fn inline_tables_are_walked_like_tables() {
    let doc = parse_doc("t.toml", "[components]\nbutton = { radius = 5 }\n").expect("valid");
    assert_eq!(doc.assignments.len(), 1);
    assert_eq!(doc.assignments[0].token.path, "components.button.radius");
}

#[test]
fn unknown_keys_warn_with_position_and_suggestion() {
    let doc = parse_doc(
        "t.toml",
        "[colors]\nbg = \"#000000\"\nacent = \"#ffffff\"\n",
    )
    .expect("unknown keys do not fail the file");
    assert_eq!(doc.assignments.len(), 1);
    assert_eq!(doc.warnings.len(), 1);
    let warning = &doc.warnings[0];
    assert_eq!((warning.line, warning.col), (3, 1));
    assert!(warning.message.contains("colors.acent"), "{warning}");
    assert!(
        warning.message.contains("did you mean `accent`"),
        "{warning}"
    );
}

#[test]
fn unknown_sections_components_and_meta_keys_warn() {
    let doc = parse_doc(
        "t.toml",
        "[meta]\nflavor = 1\n[nope]\nx = 1\n[components.gizmo]\nradius = 1\nstray = 3\n",
    )
    .expect("warnings only");
    let messages: Vec<_> = doc.warnings.iter().map(|w| w.message.as_str()).collect();
    assert!(
        messages.iter().any(|m| m.contains("meta.flavor")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("nope.x")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("components.gizmo.radius")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("components.gizmo.stray")),
        "{messages:?}"
    );
}

#[test]
fn syntax_error_reports_line_and_column() {
    let errors = invalid("[colors]\nbg = \n");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].file, "t.toml");
    assert!(errors[0].line >= 2, "{}", errors[0]);
    assert!(errors[0].col >= 1);
}

#[test]
fn bad_values_are_rejected_with_their_position() {
    let errors = invalid(
        "[colors]\nbg = \"nothex\"\n[shape]\nradius_md = \"big\"\n[spacing]\ndensity = 9\n[meta]\nappearance = \"sepia\"\n",
    );
    assert_eq!(errors.len(), 4, "{errors:?}");
    assert_eq!(errors[0].line, 2);
    assert!((5..=6).contains(&errors[0].col), "{}", errors[0]);
    assert!(errors[0].message.contains("colors.bg"), "{}", errors[0]);
    assert!(errors.iter().any(|e| e.message.contains("spacing.density")));
    assert!(errors.iter().any(|e| e.message.contains("meta.appearance")));
}

#[test]
fn a_table_where_a_value_belongs_is_an_error() {
    let errors = invalid("[colors.bg]\nx = 1\n");
    assert!(errors[0].message.contains("single value"), "{}", errors[0]);
}

#[test]
fn extends_must_be_a_plain_name() {
    let errors = invalid("[meta]\nextends = \"../../etc/passwd\"\n");
    assert!(errors[0].message.contains("meta.extends"), "{}", errors[0]);
    assert!(valid_theme_id("rounded-soft_2"));
    assert!(!valid_theme_id("a/b"));
    assert!(!valid_theme_id(""));
}

#[test]
fn terminal_palettes_are_recognized_and_not_parsed() {
    let palette = "name = \"nord\"\nlight = false\n[colors]\nbg = \"#2e3440\"\n";
    let errors = invalid(palette);
    assert!(
        errors[0].message.contains("terminal palette"),
        "{}",
        errors[0]
    );
    assert_eq!(
        read_meta("nord.toml", palette).expect("listing is lenient"),
        None
    );
}

#[test]
fn read_meta_reads_only_the_meta_table() {
    let meta = read_meta(
        "t.toml",
        "[meta]\nname = \"X\"\nappearance = \"dark\"\n[colors]\nbg = 5\n",
    )
    .expect("meta is fine")
    .expect("a GUI theme");
    assert_eq!(meta.name.as_deref(), Some("X"));
    assert_eq!(meta.appearance, Some(ThemeMode::Dark));
}

#[test]
fn at_most_eight_errors_are_reported() {
    let mut source = String::from("[spacing]\n");
    for step in [
        "s2", "s4", "s6", "s8", "s12", "s16", "s20", "s24", "s32", "s48",
    ] {
        source.push_str(&format!("{step} = -1\n"));
    }
    assert_eq!(invalid(&source).len(), MAX_DIAGNOSTICS);
}
