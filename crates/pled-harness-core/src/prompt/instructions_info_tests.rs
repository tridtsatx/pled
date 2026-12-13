use std::path::Path;

use pled_harness_types::{FOREIGN_INSTRUCTIONS_TARGET, INSTRUCTIONS_MAX_FOUND, Pricing};

use super::*;

fn info(cwd: &Path, sources: &InstructionSources, cap: usize) -> InstructionsInfo {
    instructions_info(cwd, None, cap, sources, None)
}

fn sources(names: &[&str], foreign: bool) -> InstructionSources {
    InstructionSources {
        names: names.iter().map(|n| n.to_string()).collect(),
        foreign,
    }
}

#[test]
fn only_the_default_files_are_loaded_and_the_others_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(proj.join(".cursor/rules")).unwrap();
    std::fs::write(proj.join("AGENTS.md"), "agents rules").unwrap();
    std::fs::write(proj.join("CLAUDE.md"), "claude rules").unwrap();
    std::fs::write(proj.join("GEMINI.md"), "gemini rules").unwrap();
    std::fs::write(
        proj.join(".cursor/rules/a.mdc"),
        "---\nalwaysApply: true\n---\ncursor rule\n",
    )
    .unwrap();

    let got = info(&proj, &InstructionSources::default(), 32_000);

    let loaded: Vec<&str> = got.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(loaded, [proj.join("AGENTS.md").to_str().unwrap()]);
    let targets: Vec<&str> = got.disabled.iter().map(|d| d.target.as_str()).collect();
    assert_eq!(
        targets,
        ["CLAUDE.md", "GEMINI.md", FOREIGN_INSTRUCTIONS_TARGET]
    );
    assert_eq!(
        got.disabled[0].found,
        [proj.join("CLAUDE.md").to_str().unwrap()]
    );
    assert_eq!(
        got.disabled[2].count, 1,
        "GEMINI.md is not counted as a foreign format"
    );
}

#[test]
fn an_enabled_file_is_loaded_and_no_longer_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("CLAUDE.md"), "claude rules").unwrap();
    std::fs::write(proj.join("GEMINI.md"), "gemini rules").unwrap();

    let got = info(
        &proj,
        &sources(&["AGENTS.md", "CLAUDE.md", "GEMINI.md"], true),
        32_000,
    );

    assert_eq!(
        got.files.len(),
        2,
        "GEMINI.md is read once, by name: {:?}",
        got.files
    );
    assert!(got.disabled.is_empty(), "{:?}", got.disabled);
}

#[test]
fn foreign_discovery_reads_gemini_md_without_reporting_it() {
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("GEMINI.md"), "gemini rules").unwrap();

    let got = info(&proj, &sources(&["AGENTS.md"], true), 32_000);

    assert_eq!(got.files.len(), 1);
    assert!(got.disabled.is_empty(), "{:?}", got.disabled);
}

#[test]
fn ancestors_count_and_the_listed_paths_are_capped() {
    let tmp = tempfile::tempdir().unwrap();
    let mut dir = tmp.path().to_path_buf();
    for level in 0..(INSTRUCTIONS_MAX_FOUND + 2) {
        std::fs::write(dir.join("CLAUDE.md"), "rules").unwrap();
        dir = dir.join(format!("d{level}"));
        std::fs::create_dir_all(&dir).unwrap();
    }
    let got = info(&dir, &InstructionSources::default(), 32_000);
    let claude = &got.disabled[0];
    assert_eq!(claude.count as usize, INSTRUCTIONS_MAX_FOUND + 2);
    assert_eq!(claude.found.len(), INSTRUCTIONS_MAX_FOUND);
}

#[test]
fn an_empty_claude_md_is_not_worth_a_hint() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("CLAUDE.md"), "").unwrap();
    let got = info(tmp.path(), &InstructionSources::default(), 32_000);
    assert!(got.disabled.is_empty());
}

#[test]
fn the_per_file_cap_and_the_total_cap_are_reported() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("AGENTS.md"),
        "a".repeat(INSTRUCTION_FILE_CAP_CHARS + 1),
    )
    .unwrap();
    std::fs::write(tmp.path().join("PLED.md"), "small").unwrap();

    let got = info(tmp.path(), &InstructionSources::default(), 32_000);
    let cut: Vec<bool> = got.files.iter().map(|f| f.cut).collect();
    assert_eq!(cut, [true, false]);
    assert!(!got.total_cut && got.oversized());

    let tight = info(tmp.path(), &InstructionSources::default(), 5_000);
    assert!(tight.total_cut);
    assert_eq!(tight.total_cap_chars, 5_000);
    assert!(
        tight.tokens <= 1_300,
        "tokens follow the capped text: {}",
        tight.tokens
    );
}

#[test]
fn a_file_at_its_cap_is_not_cut() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("AGENTS.md"),
        "a".repeat(INSTRUCTION_FILE_CAP_CHARS),
    )
    .unwrap();
    let got = info(tmp.path(), &InstructionSources::default(), 32_000);
    assert!(!got.files[0].cut && !got.total_cut);
}

#[test]
fn request_cost_uses_the_cache_read_price_when_known() {
    let cached = Pricing {
        input_per_m: 3.0,
        output_per_m: 15.0,
        cache_read_per_m: Some(0.3),
        cache_write_per_m: None,
        ..Pricing::default()
    };
    let (cost, cache_rate) = request_cost(10_000, Some(cached));
    assert!((cost.unwrap() - 0.003).abs() < 1e-9);
    assert!(cache_rate);

    let uncached = Pricing {
        cache_read_per_m: None,
        ..cached
    };
    let (cost, cache_rate) = request_cost(10_000, Some(uncached));
    assert!((cost.unwrap() - 0.03).abs() < 1e-9);
    assert!(!cache_rate);
}

#[test]
fn request_cost_is_unknown_without_a_price_or_for_a_free_model() {
    assert_eq!(request_cost(10_000, None), (None, false));
    let free = Pricing {
        cache_read_per_m: Some(0.0),
        ..Pricing::default()
    };
    assert_eq!(request_cost(10_000, Some(free)), (None, false));
}
