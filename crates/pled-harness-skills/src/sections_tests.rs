use crate::sections::{self, OUTLINE_MAX_ENTRIES, find, render_outline, sections};
use crate::testkit::{registry, write_skill};
use crate::{LoadLimits, SkillError};

const LIMITS: LoadLimits = LoadLimits {
    max_bytes: 300,
    inline_bytes: 200,
};

fn big_body() -> String {
    let filler = "word ".repeat(60);
    format!(
        "Intro paragraph before any heading.\n\n# Setup\n{filler}\n## Install\ninstall steps\n\
         ```\n# not a heading\n```\n## Configure\nconfigure steps\n# Usage\n{filler}\n"
    )
}

#[test]
fn headings_nest_and_skip_fenced_code() {
    let body = big_body();
    let secs = sections(&body);
    let heads: Vec<(&str, usize)> = secs.iter().map(|s| (s.heading.as_str(), s.level)).collect();
    assert_eq!(
        heads,
        vec![("Setup", 1), ("Install", 2), ("Configure", 2), ("Usage", 1)]
    );
    // `Setup` spans its sub-sections, up to the next level-1 heading.
    let setup = &body[secs[0].start..secs[0].end];
    assert!(setup.contains("configure steps") && !setup.contains("# Usage"));
    // `Install` stops at the next level-2 heading.
    let install = &body[secs[1].start..secs[1].end];
    assert!(install.contains("# not a heading") && !install.contains("configure steps"));
}

#[test]
fn find_prefers_exact_then_contains_and_ignores_hashes() {
    let secs = sections("# Setup\na\n## Setup details\nb\n");
    assert_eq!(find(&secs, "setup").unwrap().heading, "Setup");
    assert_eq!(find(&secs, "## details").unwrap().heading, "Setup details");
    assert!(find(&secs, "missing").is_none());
    assert!(find(&secs, "  ").is_none());
}

#[test]
fn outline_is_bounded() {
    let body: String = (0..OUTLINE_MAX_ENTRIES + 10)
        .map(|i| format!("# H{i}\nx\n"))
        .collect();
    let outline = render_outline(&sections(&body));
    assert_eq!(outline.lines().count(), OUTLINE_MAX_ENTRIES + 1);
    assert!(outline.ends_with("... 10 more headings\n"));
}

#[test]
fn a_large_skill_loads_as_front_matter_and_outline() {
    let dir = tempfile::tempdir().unwrap();
    write_skill(dir.path(), "big", "A big skill", &big_body());
    let reg = registry(dir.path());

    let out = reg.open("big", None, LIMITS).unwrap();
    assert!(out.contains("is large"));
    assert!(out.contains("--- front matter\nname: big\ndescription: A big skill\n---"));
    assert!(out.contains("Intro paragraph before any heading."));
    assert!(out.contains("- Setup ("));
    assert!(out.contains("  - Install ("));
    // Whole bodies are never injected: no section text in the outline.
    assert!(!out.contains("install steps"));
}

#[test]
fn a_section_loads_alone_and_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    write_skill(dir.path(), "big", "A big skill", &big_body());
    let reg = registry(dir.path());

    let install = reg.open("big", Some("install"), LIMITS).unwrap();
    assert!(install.starts_with("## Install"));
    assert!(install.contains("# not a heading") && !install.contains("configure steps"));

    // `Setup` is bigger than `max_bytes`: cut, with the marker.
    let setup = reg.open("big", Some("Setup"), LIMITS).unwrap();
    assert!(setup.ends_with("[... truncated ...]"));
    assert!(setup.len() <= LIMITS.max_bytes + "\n\n[... truncated ...]".len());
}

#[test]
fn an_unknown_section_names_the_available_ones() {
    let dir = tempfile::tempdir().unwrap();
    write_skill(dir.path(), "big", "A big skill", &big_body());
    let err = registry(dir.path())
        .open("big", Some("nope"), LIMITS)
        .unwrap_err();
    assert!(matches!(err, SkillError::SectionNotFound { .. }));
    assert!(
        err.to_string()
            .contains("Setup | Install | Configure | Usage")
    );
}

#[test]
fn small_and_headingless_bodies_load_whole() {
    let dir = tempfile::tempdir().unwrap();
    write_skill(dir.path(), "small", "s", "# T\nshort\n");
    write_skill(dir.path(), "flat", "f", &"plain text ".repeat(100));
    let reg = registry(dir.path());

    assert_eq!(reg.open("small", None, LIMITS).unwrap(), "# T\nshort\n");
    // No headings, over `inline_bytes`: the capped body, as before.
    let flat = reg.open("flat", None, LIMITS).unwrap();
    assert!(flat.starts_with("plain text") && flat.ends_with("[... truncated ...]"));
    assert!(sections::sections("no headings").is_empty());
}
