use std::path::Path;
use std::sync::Arc;

use super::*;

fn write_skill(root: &Path, dir: &str, name: &str, desc: &str) {
    let dir = root.join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {desc}\n---\nbody of {name}\n"),
    )
    .unwrap();
}

fn names(registry: &SkillRegistry) -> Vec<(String, String)> {
    registry
        .skills()
        .iter()
        .map(|s| (s.name.clone(), s.description.clone()))
        .collect()
}

#[test]
fn project_skills_shadow_global_ones_and_new_files_show_up_without_a_restart() {
    let global = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    write_skill(global.path(), "review", "review", "global review");
    write_skill(global.path(), "deploy", "deploy", "global deploy");
    let (base, _) = SkillRegistry::load(&[global.path().to_path_buf()]);
    let overlay = SkillOverlay::for_project(Arc::new(base), project.path());

    // No project skills: the global registry itself, not a copy.
    let first = overlay.current();
    assert_eq!(names(&first).len(), 2);

    let pled = project.path().join(".pled").join("skills");
    let claude = project.path().join(".claude").join("skills");
    write_skill(&pled, "review", "review", "project review");
    write_skill(&claude, "review", "review", "claude review");
    write_skill(&claude, "lint", "lint", "claude lint");

    let view = overlay.current();
    assert_eq!(
        names(&view),
        vec![
            ("deploy".to_string(), "global deploy".to_string()),
            ("lint".to_string(), "claude lint".to_string()),
            ("review".to_string(), "project review".to_string()),
        ]
    );
    // Unchanged files: the cached layer comes back.
    assert!(Arc::ptr_eq(&view, &overlay.current()));

    // A removed skill disappears.
    std::fs::remove_dir_all(claude.join("lint")).unwrap();
    assert!(overlay.current().get("lint").is_none());
}
