use super::*;

fn server(name: &str, description: &str, tools: Option<usize>) -> CliServer {
    CliServer {
        name: name.into(),
        description: description.into(),
        tools,
    }
}

#[test]
fn no_cli_servers_means_no_section() {
    assert_eq!(render_index(&[]), None);
}

#[test]
fn a_line_names_the_server_its_tool_count_and_description() {
    let out = render_index(&[
        server("github", "GitHub issues and pull requests.", Some(31)),
        server("one", "", Some(1)),
        server("fresh", "tools: a, b", None),
    ])
    .expect("section");
    assert!(out.starts_with("Their tools have no schemas here"), "{out}");
    assert!(out.contains("pled mcp describe <server> [<tool>]"), "{out}");
    assert!(
        out.contains("- github (31 tools): GitHub issues and pull requests.\n"),
        "{out}"
    );
    assert!(out.contains("- one (1 tool)\n"), "{out}");
    assert!(out.contains("- fresh: tools: a, b\n"), "{out}");
}

#[test]
fn a_long_description_is_cut_to_the_line_cap() {
    let out = render_index(&[server("big", &"word ".repeat(200), Some(2))]).unwrap();
    let line = out.lines().find(|l| l.starts_with("- big")).unwrap();
    assert!(line.chars().count() <= INDEX_LINE_CHARS, "{line}");
    assert!(line.ends_with("..."), "{line}");
}

#[test]
fn only_the_first_sentence_of_the_description_is_kept() {
    assert_eq!(
        one_line(
            "Search code. Also does other things.\n\nSecond paragraph.",
            160
        ),
        "Search code."
    );
    assert_eq!(
        one_line("use e.g. a thing. then more", 160),
        "use e.g. a thing."
    );
}

#[test]
fn many_servers_are_capped_with_a_count() {
    let servers: Vec<CliServer> = (0..40)
        .map(|i| server(&format!("srv{i:02}"), "does things", Some(3)))
        .collect();
    let out = render_index(&servers).unwrap();
    let lines = out.lines().filter(|l| l.starts_with("- srv")).count();
    assert_eq!(lines, MAX_INDEX_SERVERS);
    assert!(
        out.contains("- ... and 24 more; `pled mcp list` names them all."),
        "{out}"
    );
    assert!(
        out.chars().count() <= MAX_INDEX_CHARS + 100,
        "{}",
        out.len()
    );
}

#[test]
fn the_total_size_cap_applies_before_the_server_cap() {
    let servers: Vec<CliServer> = (0..16)
        .map(|i| server(&format!("srv{i:02}"), &"d".repeat(400), Some(3)))
        .collect();
    let out = render_index(&servers).unwrap();
    assert!(
        out.chars().count() <= MAX_INDEX_CHARS + 100,
        "{}",
        out.len()
    );
    assert!(out.contains("more; `pled mcp list`"), "{out}");
}

#[test]
fn without_bash_the_bounded_notice_offers_no_cli_commands() {
    let servers: Vec<_> = (0..40)
        .map(|i| server(&format!("srv{i:02}"), &"я".repeat(400), Some(3)))
        .collect();
    let out = render_unavailable(&servers).unwrap();
    assert!(out.contains("unavailable") && out.contains("srv00"));
    assert!(out.contains("more") && !out.contains("pled mcp"));
    assert!(out.chars().count() <= MAX_INDEX_CHARS + 100);
    assert!(out.matches("- srv").count() <= MAX_INDEX_SERVERS);
}

#[test]
fn the_digest_lists_tool_names_that_fit() {
    assert_eq!(tool_digest(&["a", "b"]), "tools: a, b");
    let names: Vec<String> = (0..50).map(|i| format!("tool_number_{i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let digest = tool_digest(&refs);
    assert!(digest.ends_with(", ..."), "{digest}");
    assert!(digest.chars().count() <= 110, "{digest}");
}
