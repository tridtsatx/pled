use crate::{ListingLimits, LoadLimits, SkillRegistry};

#[test]
fn office_documents_bundled_skill_loads_inline_and_is_searchable() {
    let reg = SkillRegistry::bundled();
    let skill = reg.get("office-documents").expect("bundled skill exists");
    assert!(skill.is_bundled());
    assert!(!skill.description.is_empty());

    // Fits inside default inline cap (4096 bytes) so one `skill` call loads the whole guide.
    let opened = reg
        .open(
            "office-documents",
            None,
            LoadLimits {
                max_bytes: 16_384,
                inline_bytes: 4096,
            },
        )
        .expect("open bundled skill");
    assert!(opened.contains("\"$PLED_EXE\" doc build"), "{opened}");
    assert!(opened.contains("<document>"), "{opened}");
    assert!(opened.contains("<presentation"), "{opened}");
    assert!(opened.contains("<workbook"), "{opened}");
    assert!(
        !opened.contains("its outline follows"),
        "bundled skill should load whole inline under 4096 bytes"
    );

    let hits = reg.search("docx pptx xlsx xml", 5);
    assert!(hits.iter().any(|h| h.name == "office-documents"));
}

#[test]
fn bundled_skills_are_listed_only_when_pinned() {
    let limits = ListingLimits {
        budget_tokens: 600,
        max_listed: 20,
        auto_pinned: 3,
    };
    let reg = SkillRegistry::bundled();
    assert!(reg.listing(limits).is_empty());

    let tmp = tempfile::tempdir().unwrap();
    crate::testkit::write_skill(tmp.path(), "mine", "My own skill", "body");
    let (user, _) = SkillRegistry::load(&[tmp.path().to_path_buf()]);
    let layered = user.layered_over(&SkillRegistry::bundled());
    let listing = layered.listing(limits);
    let names: Vec<_> = listing.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["mine"]);
    assert_eq!(listing.hidden, 0);

    let pinned = SkillRegistry::bundled().with_policy(vec!["office-documents".into()], vec![]);
    assert_eq!(pinned.listing(limits).entries.len(), 1);
}

#[test]
fn user_skill_shadows_bundled_and_policy_can_disable_it() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("office-documents");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        "---\nname: office-documents\ndescription: Custom override\n---\nCustom body",
    )
    .unwrap();

    let (user_reg, _) = SkillRegistry::load(&[tmp.path().to_path_buf()]);
    let layered = user_reg.layered_over(&SkillRegistry::bundled());
    assert_eq!(
        layered.get("office-documents").unwrap().description,
        "Custom override"
    );
    assert_eq!(
        layered.body("office-documents", 1000).unwrap(),
        "Custom body"
    );

    let disabled = SkillRegistry::bundled().with_policy(vec![], vec!["office-documents".into()]);
    assert!(disabled.get("office-documents").is_none());
}

#[test]
fn bug_report_bundled_skill_loads_inline_and_is_searchable() {
    let reg = SkillRegistry::bundled();
    let skill = reg.get("bug-report").expect("bundled skill exists");
    assert!(skill.is_bundled());
    let opened = reg
        .open(
            "bug-report",
            None,
            LoadLimits {
                max_bytes: 16_384,
                inline_bytes: 4096,
            },
        )
        .expect("open bundled skill");
    assert!(
        opened.contains("\"$PLED_EXE\" bugreport --dry-run"),
        "{opened}"
    );
    let hits = reg.search("bugreport feedback anonymous", 5);
    assert!(hits.iter().any(|h| h.name == "bug-report"));
}
