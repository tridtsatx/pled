use super::*;

#[cfg(target_os = "macos")]
#[test]
fn core_text_handles_emoji_without_loading_a_font_file() {
    assert!(emoji_font_path().is_none());
}

#[cfg(not(any(target_os = "macos", windows)))]
#[test]
fn finds_the_first_installed_emoji_font_under_the_roots() {
    let dir = std::env::temp_dir().join(format!("pled-fonts-{}", std::process::id()));
    let user = dir.join("user");
    let system = dir.join("system");
    std::fs::create_dir_all(system.join("truetype/noto")).expect("mkdir");
    std::fs::write(system.join("truetype/noto/NotoColorEmoji.ttf"), b"font").expect("write");
    let roots = vec![user, system.clone()];
    assert_eq!(
        find_emoji_font(&roots),
        Some(system.join("truetype/noto/NotoColorEmoji.ttf"))
    );
    assert_eq!(find_emoji_font(&[dir.join("none")]), None);
    let _ = std::fs::remove_dir_all(&dir);
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_bare_text_system_gets_every_face_and_the_emoji_font() {
    let need = missing(&[]);
    assert_eq!(need.faces.len(), FILES.len());
    assert!(need.emoji);
}

#[test]
fn families_the_host_already_has_are_not_registered_again() {
    let need = missing(&names(&[UI, "Noto Color Emoji"]));
    assert_eq!(need.faces.len(), 2, "only the two mono faces remain");
    assert!(!need.emoji);
    assert!(missing(&names(&[UI, MONO])).faces.is_empty());
}
