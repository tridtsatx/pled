use pled_harness_types::{Reply, SKILL_DESCRIPTION_MAX_CHARS};

#[test]
fn listed_skills_keep_their_names_and_clip_descriptions() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("long");
    std::fs::create_dir_all(&dir).unwrap();
    let desc = "x".repeat(SKILL_DESCRIPTION_MAX_CHARS + 50);
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: long\ndescription: {desc}\n---\nbody\n"),
    )
    .unwrap();
    let (registry, _) = pled_harness_skills::SkillRegistry::load(&[root.path().to_path_buf()]);

    let Reply::Skills { skills, warnings } = super::reply(&registry) else {
        panic!("expected Reply::Skills");
    };
    assert_eq!(skills.len(), 1);
    assert_eq!(skills[0].name, "long");
    assert_eq!(
        skills[0].description.chars().count(),
        SKILL_DESCRIPTION_MAX_CHARS
    );
    assert!(warnings.is_empty());
}
