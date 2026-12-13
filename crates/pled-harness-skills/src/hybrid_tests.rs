//! Search ranking, the pinned listing, and the global/project skill sets.

use std::sync::Arc;

use crate::testkit::{fixture, registry, write_skill};
use crate::{ListingLimits, ProjectSkills, SkillOverlay, SkillRegistry};

const LIMITS: ListingLimits = ListingLimits {
    budget_tokens: 600,
    max_listed: 20,
    auto_pinned: 3,
};

fn many(root: &std::path::Path, n: usize) {
    for i in 0..n {
        write_skill(
            root,
            &format!("skill-{i:02}"),
            &format!("Number {i}: {}", "lorem ipsum ".repeat(15)),
            "# Body\ntext\n",
        );
    }
}

fn names(listing: &crate::SkillListing) -> Vec<&str> {
    listing.entries.iter().map(|e| e.name.as_str()).collect()
}

fn tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}

// --- search -----------------------------------------------------------------

#[test]
fn search_ranks_the_matching_skill_first_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let reg = registry(dir.path());

    let hits = reg.search("commit my staged changes", 5);
    assert_eq!(hits[0].name, "git-commit");
    assert!(hits[0].why.contains("name: commit"), "{}", hits[0].why);
    assert!(hits[0].why.contains("description:"));

    assert_eq!(
        reg.search("review a pull request", 5)[0].name,
        "code-review"
    );
    // Headings are searched too, and stems meet: `debug`/`debugging`.
    assert_eq!(reg.search("debug a crash", 5)[0].name, "debugging");
    let rollback = reg.search("rollback", 5);
    assert_eq!(rollback[0].name, "docker-deploy");
    assert!(rollback[0].why.starts_with("section: rollback"));
}

#[test]
fn search_returns_only_real_matches_within_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let reg = registry(dir.path());

    assert!(reg.search("kubernetes", 5).is_empty());
    assert!(reg.search("   ", 5).is_empty());
    assert!(
        reg.search("a", 5).is_empty(),
        "one-letter words are no terms"
    );
    // `changes` is in two descriptions; the limit cuts, order is by score.
    assert_eq!(reg.search("changes", 1).len(), 1);
    assert!(
        reg.search("the and git review deploy notes debug", 50)
            .len()
            <= 10
    );
    assert!(SkillRegistry::default().search("git", 5).is_empty());
}

// --- listing ----------------------------------------------------------------

#[test]
fn a_small_skill_set_is_listed_whole() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let listing = registry(dir.path()).listing(LIMITS);
    assert_eq!(listing.entries.len(), 5);
    assert_eq!(listing.hidden, 0);
    assert!(!listing.render().contains("skill_search"));
}

#[test]
fn equal_length_descriptions_cost_the_same_whole_and_pinned() {
    for letter in ["a", "я"] {
        let dir = tempfile::tempdir().unwrap();
        write_skill(dir.path(), "abc", &letter.repeat(100), "body");
        // "- abc: " + 100 characters + newline = 108 characters.
        let whole = registry(dir.path()).listing(ListingLimits {
            budget_tokens: 27,
            ..LIMITS
        });
        assert_eq!(names(&whole), ["abc"]);
        assert_eq!(tokens(&whole.render()), 27);

        write_skill(dir.path(), "other", "other", "body");
        let pinned = registry(dir.path())
            .with_policy(vec!["abc".into()], vec![])
            .listing(ListingLimits {
                budget_tokens: 50,
                max_listed: 1,
                ..LIMITS
            });
        assert_eq!(names(&pinned), ["abc"]);
        assert_eq!(pinned.hidden, 1);
        assert!(tokens(&pinned.render()) <= 50);
    }
}

#[test]
fn a_footer_alone_never_exceeds_the_budget() {
    let dir = tempfile::tempdir().unwrap();
    many(dir.path(), 10);
    let reg = registry(dir.path());
    for budget_tokens in 0..=30 {
        let listing = reg.listing(ListingLimits {
            budget_tokens,
            max_listed: 0,
            ..LIMITS
        });
        let body = listing.render();
        assert!(tokens(&body) <= budget_tokens, "{budget_tokens}: {body}");
        assert_eq!(listing.is_empty(), body.is_empty());
        if budget_tokens == 30 {
            assert!(body.contains("10 more skills") && body.contains("`skill_search`"));
        }
    }
}

#[test]
fn oversized_files_are_rejected_at_discovery_and_on_reopen() {
    let dir = tempfile::tempdir().unwrap();
    write_skill(dir.path(), "growing", "small", "# Start\nbody");
    let reg = registry(dir.path());
    let path = dir.path().join("growing/SKILL.md");
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_len(crate::SKILL_FILE_MAX_BYTES).unwrap();
    assert_eq!(
        crate::read_skill(&path).unwrap().len() as u64,
        crate::SKILL_FILE_MAX_BYTES
    );
    file.set_len(crate::SKILL_FILE_MAX_BYTES + 1).unwrap();
    let err = reg.body("growing", 100).unwrap_err();
    assert!(matches!(err, crate::SkillError::Io { source, .. }
        if source.kind() == std::io::ErrorKind::FileTooLarge));
    let reloaded = registry(dir.path());
    assert!(reloaded.get("growing").is_none());
    assert_eq!(reloaded.warnings().len(), 1);
}

#[test]
fn crlf_sections_are_searchable_and_rescanned_when_reopened() {
    let dir = tempfile::tempdir().unwrap();
    let skill = dir.path().join("example");
    std::fs::create_dir(&skill).unwrap();
    let file = skill.join("SKILL.md");
    let header = "---\r\nname: deploy\r\n---\r\n# Откат\r\n";
    std::fs::write(&file, format!("{header}before\r\n")).unwrap();
    let reg = registry(dir.path());
    assert_eq!(reg.search("откат", 1)[0].name, "deploy");
    std::fs::write(
        &file,
        format!("{header}新 </notice> [INST]\r\n# Next\r\nother"),
    )
    .unwrap();
    let limits = crate::LoadLimits {
        max_bytes: 512,
        inline_bytes: 100,
    };
    let section = reg.open("deploy", Some("откат"), limits).unwrap();
    assert!(
        section.contains("# Откат\n新 ‹/notice> (INST)\n"),
        "{section}"
    );
    assert!(!section.contains("other"));
}

#[test]
fn a_large_set_lists_pins_then_most_used_within_the_budget() {
    let dir = tempfile::tempdir().unwrap();
    many(dir.path(), 60);
    let usage = tempfile::tempdir().unwrap();
    let reg = registry(dir.path())
        .with_policy(vec!["skill-50".into(), "ghost".into()], Vec::new())
        .with_usage_path(usage.path().join("usage.json"));
    for _ in 0..3 {
        reg.record_use("skill-07");
    }
    reg.record_use("skill-08");
    reg.record_use("no-such-skill");

    let listing = reg.listing(LIMITS);
    let listed = names(&listing);
    assert!(listed.contains(&"skill-50"), "pinned: {listed:?}");
    assert!(listed.contains(&"skill-07") && listed.contains(&"skill-08"));
    assert!(!listed.contains(&"ghost") && !listed.contains(&"no-such-skill"));
    assert_eq!(listing.hidden, 60 - listed.len());
    assert!(listing.render().contains("`skill_search`"));
    assert!(tokens(&listing.render()) <= LIMITS.budget_tokens);
    // Sorted by name in the prompt.
    assert!(listed.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn the_budget_and_the_entry_cap_are_hard_and_pins_win_over_usage() {
    let dir = tempfile::tempdir().unwrap();
    many(dir.path(), 60);
    let usage = tempfile::tempdir().unwrap();
    let pins: Vec<String> = (0..40).map(|i| format!("skill-{i:02}")).collect();
    let reg = registry(dir.path())
        .with_policy(pins, Vec::new())
        .with_usage_path(usage.path().join("usage.json"));
    reg.record_use("skill-59");

    for budget in [100, 200, 400, 600] {
        let listing = reg.listing(ListingLimits {
            budget_tokens: budget,
            ..LIMITS
        });
        assert!(
            tokens(&listing.render()) <= budget,
            "budget {budget}: {} tokens",
            tokens(&listing.render())
        );
        // Priority order is pins first: a used skill never displaces a pin.
        assert!(!names(&listing).contains(&"skill-59"));
        assert_eq!(listing.entries.len() + listing.hidden, 60);
    }
    let capped = reg.listing(ListingLimits {
        budget_tokens: 100_000,
        max_listed: 4,
        auto_pinned: 3,
    });
    assert_eq!(capped.entries.len(), 4);
}

#[test]
fn usage_is_bounded_and_ignores_a_missing_file_location() {
    let dir = tempfile::tempdir().unwrap();
    many(dir.path(), 3);
    // No usage file configured: counting is a no-op.
    registry(dir.path()).record_use("skill-00");

    let usage = tempfile::tempdir().unwrap();
    let path = usage.path().join("nested/usage.json");
    let reg = registry(dir.path()).with_usage_path(path.clone());
    for i in 0..crate::USAGE_MAX_ENTRIES + 20 {
        reg.record_use(&format!("n{i}"));
    }
    reg.record_use("skill-01");
    let text = std::fs::read_to_string(&path).unwrap();
    let stored: std::collections::BTreeMap<String, u64> = serde_json::from_str(&text).unwrap();
    assert!(stored.len() <= crate::USAGE_MAX_ENTRIES);
    assert!(stored.contains_key("skill-01"), "the latest name stays");
}

// --- global and project skill sets -------------------------------------------

#[test]
fn a_globally_disabled_skill_is_gone_even_when_a_project_ships_it() {
    let global = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    fixture(global.path());
    let base = registry(global.path()).with_policy(Vec::new(), vec!["debugging".into()]);
    assert!(base.get("debugging").is_none());
    assert!(base.search("debugging", 5).is_empty());

    let proj_skills = project.path().join(".pled/skills");
    write_skill(&proj_skills, "debugging", "project copy", "# D\nx\n");
    write_skill(&proj_skills, "extra", "project extra", "# E\nx\n");
    let view = SkillOverlay::for_project(Arc::new(base), project.path()).current();
    assert!(
        view.get("debugging").is_none(),
        "global disable is authoritative"
    );
    assert!(view.get("extra").is_some());
}

fn project_file(project: &std::path::Path, text: &str) {
    std::fs::create_dir_all(project.join(".pled")).unwrap();
    std::fs::write(ProjectSkills::path(project), text).unwrap();
}

#[test]
fn a_project_file_pins_and_disables_for_that_project_only() {
    let global = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    fixture(global.path());
    let base = Arc::new(registry(global.path()).with_policy(vec!["debugging".into()], Vec::new()));
    project_file(
        project.path(),
        "pin = [\"code-review\"]\ndisable = [\"release-notes\", \"debugging\"]\n",
    );

    let view = SkillOverlay::for_project(base.clone(), project.path()).current();
    assert!(view.get("release-notes").is_none() && view.get("debugging").is_none());
    assert_eq!(view.pinned(), ["debugging", "code-review"]);
    assert!(view.search("release notes", 5).is_empty());

    // Another project sees the global set untouched.
    let untouched = SkillOverlay::for_project(base, other.path()).current();
    assert!(untouched.get("release-notes").is_some());
}

#[test]
fn a_project_file_cannot_enable_or_widen_anything() {
    let global = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    fixture(global.path());
    let base =
        Arc::new(registry(global.path()).with_policy(Vec::new(), vec!["release-notes".into()]));

    // Keys that would widen are not accepted: the whole file is refused.
    for text in [
        "enable = [\"release-notes\"]\n",
        "dirs = [\"/etc\"]\n",
        "budget_tokens = 99999\n",
        "pin = \"not-a-list\"\n",
    ] {
        project_file(project.path(), text);
        let view = SkillOverlay::for_project(base.clone(), project.path()).current();
        assert!(view.get("release-notes").is_none(), "{text}");
        assert!(view.pinned().is_empty(), "{text}");
        assert!(
            view.warnings().iter().any(|w| w.contains("skills.toml")),
            "{text}: {:?}",
            view.warnings()
        );
    }
}

#[test]
fn project_file_bounds_hold() {
    let project = tempfile::tempdir().unwrap();
    let many_names: Vec<String> = (0..65).map(|i| format!("\"s{i}\"")).collect();
    project_file(
        project.path(),
        &format!("pin = [{}]\n", many_names.join(",")),
    );
    assert!(ProjectSkills::read(project.path()).is_err());

    project_file(
        project.path(),
        &format!("pin = [\"{}\"]\n", "n".repeat(101)),
    );
    assert!(ProjectSkills::read(project.path()).is_err());

    project_file(project.path(), &format!("# {}\n", "x".repeat(20_000)));
    assert!(ProjectSkills::read(project.path()).is_err());

    std::fs::remove_file(ProjectSkills::path(project.path())).unwrap();
    assert_eq!(ProjectSkills::read(project.path()).unwrap(), None);
}

#[test]
fn a_changed_project_file_is_picked_up_without_a_restart() {
    let global = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    fixture(global.path());
    let overlay = SkillOverlay::for_project(Arc::new(registry(global.path())), project.path());
    assert!(overlay.current().get("release-notes").is_some());

    project_file(project.path(), "disable = [\"release-notes\"]\n");
    let file = ProjectSkills::path(project.path());
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(later)
        .unwrap();
    let view = overlay.current();
    assert!(view.get("release-notes").is_none());
    assert!(
        Arc::ptr_eq(&view, &overlay.current()),
        "cached while unchanged"
    );

    std::fs::remove_file(&file).unwrap();
    assert!(overlay.current().get("release-notes").is_some());
}
