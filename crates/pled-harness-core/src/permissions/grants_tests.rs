use std::path::Path;

use super::*;

fn grants(dir: &Path, project: &str) -> Grants {
    Grants::new(dir.join(FILE_NAME), Path::new(project))
}

fn texts(rules: &[Rule]) -> Vec<&str> {
    rules.iter().map(Rule::text).collect()
}

#[tokio::test]
async fn a_grant_persists_for_its_project_only() {
    let dir = tempfile::tempdir().unwrap();
    let app = grants(dir.path(), "/home/me/app");
    let other = grants(dir.path(), "/home/me/other");
    assert!(app.load().await.is_empty(), "no file: no grants");

    app.add("bash:cargo clean *".to_string()).await.unwrap();
    app.add("github__get_pr".to_string()).await.unwrap();
    // Granting twice keeps one entry.
    app.add("bash:cargo clean *".to_string()).await.unwrap();

    assert_eq!(
        texts(&app.load().await),
        ["bash:cargo clean *", "github__get_pr"]
    );
    assert!(other.load().await.is_empty());

    // A fresh handle (another session in the same project) sees them too.
    let again = grants(dir.path(), "/home/me/app");
    assert_eq!(again.load().await.len(), 2);

    let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
    assert!(text.contains("/home/me/app"), "{text}");
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name() != FILE_NAME)
        .collect();
    assert!(leftovers.is_empty(), "no temp file stays behind");
}

#[tokio::test]
async fn an_invalid_file_grants_nothing_and_is_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE_NAME);
    std::fs::write(&path, "projects = [not toml").unwrap();
    let app = grants(dir.path(), "/p");
    assert!(app.load().await.is_empty());
    assert!(matches!(
        app.add("bash:ls *".to_string()).await,
        Err(GrantError::Parse { .. })
    ));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "projects = [not toml"
    );
}

#[tokio::test]
async fn hand_edited_invalid_rules_are_skipped() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(FILE_NAME),
        "[projects.\"/p\"]\nallow = [\"bash:$X\", \"bash:make *\"]\n",
    )
    .unwrap();
    assert_eq!(
        texts(&grants(dir.path(), "/p").load().await),
        ["bash:make *"]
    );
}

#[tokio::test]
async fn the_file_and_each_project_are_capped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE_NAME);
    let allow: Vec<String> = (0..MAX_RULES).map(|i| format!("\"tool_{i}\"")).collect();
    std::fs::write(
        &path,
        format!("[projects.\"/p\"]\nallow = [{}]\n", allow.join(", ")),
    )
    .unwrap();
    let app = grants(dir.path(), "/p");
    assert!(matches!(
        app.add("tool_overflow".to_string()).await,
        Err(GrantError::Full)
    ));
    assert_eq!(app.load().await.len(), MAX_RULES);

    let padding = " ".repeat(usize::try_from(MAX_FILE_BYTES).unwrap() + 1);
    std::fs::write(&path, padding).unwrap();
    assert!(app.load().await.is_empty());
    assert!(matches!(
        app.add("tool_x".to_string()).await,
        Err(GrantError::TooLarge { .. })
    ));
}

#[test]
fn the_default_file_sits_next_to_the_config() {
    assert_eq!(
        Grants::default_file(Path::new("/home/me/.config/pled/config.toml")),
        Path::new("/home/me/.config/pled/project-permissions.toml")
    );
}
