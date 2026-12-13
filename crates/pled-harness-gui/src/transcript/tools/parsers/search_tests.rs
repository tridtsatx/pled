use super::*;

#[test]
fn parses_ripgrep_matches_and_ls_entries() {
    let rg = "\
crates/pled-harness-gui/src/theme/resolve.rs:66: const SURFACE_MIX: f32 = 0.35;
crates/pled-harness-gui/src/theme/resolve.rs:71:         p.surface = Some(mix(p.selected_bg, p.faint, SURFACE_MIX));
crates/pled-harness-gui/src/theme.rs:21:         surface: derive(SURFACE_MIX),
";
    let groups = parse_search_matches(rg).expect("parses search matches");
    assert_eq!(groups.len(), 2);
    assert_eq!(
        groups[0].path,
        "crates/pled-harness-gui/src/theme/resolve.rs"
    );
    assert_eq!(groups[0].matches.len(), 2);
    assert_eq!(groups[0].matches[0].line_number, 66);

    let ls = "total 16\nmod.rs\ntool_row.rs\n";
    let entries = parse_list_entries(ls);
    assert_eq!(entries, vec!["mod.rs", "tool_row.rs"]);
}
