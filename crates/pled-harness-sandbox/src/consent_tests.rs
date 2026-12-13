use super::*;

const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[test]
fn approval_is_keyed_by_project_and_content() {
    let mut store = ConsentStore::default();
    store.approve(PathBuf::from("/p/one"), HASH_A.to_owned());
    assert!(store.is_approved(Path::new("/p/one"), HASH_A));
    assert!(
        !store.is_approved(Path::new("/p/one"), HASH_B),
        "edited file"
    );
    assert!(
        !store.is_approved(Path::new("/p/two"), HASH_A),
        "other project"
    );
    assert!(!store.is_approved(Path::new("/p/one/sub"), HASH_A));
}

#[test]
fn a_new_approval_replaces_the_projects_old_one() {
    let mut store = ConsentStore::default();
    store.approve(PathBuf::from("/p"), HASH_A.to_owned());
    store.approve(PathBuf::from("/p"), HASH_B.to_owned());
    assert_eq!(store.approvals().len(), 1);
    assert!(!store.is_approved(Path::new("/p"), HASH_A));
    assert!(store.is_approved(Path::new("/p"), HASH_B));
}

#[test]
fn revoke_removes_only_that_project() {
    let mut store = ConsentStore::default();
    store.approve(PathBuf::from("/p"), HASH_A.to_owned());
    store.approve(PathBuf::from("/q"), HASH_A.to_owned());
    assert!(store.revoke(Path::new("/p")));
    assert!(!store.revoke(Path::new("/p")));
    assert!(store.is_approved(Path::new("/q"), HASH_A));
}

#[test]
fn the_store_is_capped_and_evicts_the_oldest() {
    let mut store = ConsentStore::default();
    for n in 0..MAX_APPROVALS + 5 {
        store.approve(PathBuf::from(format!("/p/{n}")), HASH_A.to_owned());
    }
    assert_eq!(store.approvals().len(), MAX_APPROVALS);
    assert!(!store.is_approved(Path::new("/p/0"), HASH_A));
    assert!(store.is_approved(Path::new(&format!("/p/{}", MAX_APPROVALS + 4)), HASH_A));
}

#[test]
fn save_and_load_round_trip_with_private_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/sandbox-consent.toml");
    let mut store = ConsentStore::default();
    store.approve(PathBuf::from("/p"), HASH_A.to_owned());
    store.save(&path).unwrap();
    assert_eq!(ConsentStore::load(&path).unwrap(), store);
    assert!(!path.with_extension("toml.tmp").exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn missing_file_is_empty_and_corrupt_file_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("consent.toml");
    assert_eq!(ConsentStore::load(&path).unwrap(), ConsentStore::default());
    std::fs::write(&path, "approved = 7").unwrap();
    assert!(matches!(
        ConsentStore::load(&path),
        Err(ConsentError::Parse { .. })
    ));
}

#[test]
fn an_oversized_file_is_trimmed_to_the_newest_entries_on_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("consent.toml");
    let mut text = String::new();
    for n in 0..MAX_APPROVALS + 3 {
        text.push_str(&format!(
            "[[approved]]\nproject = \"/p/{n}\"\nsha256 = \"{HASH_A}\"\n"
        ));
    }
    std::fs::write(&path, text).unwrap();
    let store = ConsentStore::load(&path).unwrap();
    assert_eq!(store.approvals().len(), MAX_APPROVALS);
    assert!(!store.is_approved(Path::new("/p/2"), HASH_A));
    assert!(store.is_approved(Path::new("/p/3"), HASH_A));
}
