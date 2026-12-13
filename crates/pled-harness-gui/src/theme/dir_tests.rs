use super::*;

fn dir() -> (tempfile::TempDir, ThemeDir) {
    let temp = tempfile::tempdir().expect("tempdir");
    let themes = ThemeDir::new(temp.path().join("themes"));
    (temp, themes)
}

#[test]
fn listing_starts_with_builtins_and_survives_a_missing_directory() {
    let (_temp, themes) = dir();
    let ids: Vec<_> = themes.list().into_iter().map(|t| t.id).collect();
    assert_eq!(ids, ["graphite", "pled-light"]);
}

#[test]
fn listing_reads_meta_only_and_flags_broken_files() {
    let (_temp, themes) = dir();
    themes
        .write(
            "alpha",
            "[meta]\nname = \"Alpha\"\nappearance = \"light\"\n[colors]\nbg = 5\n",
        )
        .expect("write");
    themes.write("beta", "[meta\nname =").expect("write");
    themes
        .write(
            "nord",
            "name = \"nord\"\nlight = false\n[colors]\nbg = \"#2e3440\"\n",
        )
        .expect("write");
    themes
        .write("graphite", "[meta]\nname = \"shadow\"\n")
        .expect("write");
    std::fs::write(themes.path().join("notes.txt"), "x").expect("write");
    std::fs::write(themes.path().join("bad name.toml"), "x").expect("write");

    let listing = themes.list();
    let ids: Vec<_> = listing.iter().map(|t| t.id.as_str()).collect();
    // Builtins, then files by name; the shadowing "graphite" file, the terminal palette, the
    // non-toml file and the unusable file name are not listed.
    assert_eq!(ids, ["graphite", "pled-light", "alpha", "beta"]);
    let alpha = &listing[2];
    assert_eq!(alpha.label, "Alpha");
    assert_eq!(alpha.appearance, Some(ThemeMode::Light));
    assert!(
        alpha.error.is_none(),
        "body values are not read for the list"
    );
    assert!(listing[3].error.is_some());
}

#[test]
fn write_is_atomic_and_validates_the_name() {
    let (_temp, themes) = dir();
    let path = themes
        .write("mine", "[meta]\nname = \"Mine\"\n")
        .expect("write");
    assert_eq!(path, themes.path().join("mine.toml"));
    assert!(!themes.path().join("mine.toml.tmp").exists());
    assert!(matches!(
        themes.write("../escape", "x"),
        Err(ThemeError::BadName(_))
    ));
}

#[test]
fn read_caps_the_file_size() {
    let (_temp, themes) = dir();
    let huge = "#".repeat(MAX_THEME_FILE_BYTES as usize + 1);
    themes.write("huge", &huge).expect("write");
    assert!(matches!(themes.read("huge"), Err(ThemeError::Invalid(_))));
    assert!(matches!(themes.read("absent"), Ok(None)));
}

#[test]
fn unused_id_skips_files_and_builtins() {
    let (_temp, themes) = dir();
    assert_eq!(themes.unused_id("graphite"), "graphite-2");
    assert_eq!(themes.unused_id("mine"), "mine");
    themes.write("mine", "").expect("write");
    themes.write("mine-2", "").expect("write");
    assert_eq!(themes.unused_id("mine"), "mine-3");
}
