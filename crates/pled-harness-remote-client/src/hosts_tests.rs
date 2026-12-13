use std::path::Path;

use pled_harness_config::Paths;

use super::*;

fn pair_on_disk(local: &Paths, name: &str) {
    let dir = remotes_dir(local).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(crate::identity_path(&dir), "{}").unwrap();
}

#[test]
fn names_are_plain_directory_names() {
    for good in [
        "vps",
        "default",
        "build-box_2",
        "eu.west",
        &"a".repeat(MAX_NAME_CHARS),
    ] {
        assert!(is_valid_name(good), "{good}");
    }
    for bad in [
        "",
        ".",
        "..",
        ".hidden",
        "a/b",
        "a\\b",
        "with space",
        "ünï",
        &"a".repeat(MAX_NAME_CHARS + 1),
    ] {
        assert!(!is_valid_name(bad), "{bad}");
    }
}

#[test]
fn a_host_lives_under_the_state_dir_and_keeps_the_local_config() {
    let local = Paths::under(Path::new("/home/u/.pled"));
    let host = RemoteHost::new(&local, " vps ").unwrap();
    assert_eq!(host.name(), "vps");
    assert_eq!(host.dir(), Path::new("/home/u/.pled/state/remotes/vps"));
    assert_eq!(
        crate::identity_path(host.dir()),
        Path::new("/home/u/.pled/state/remotes/vps/remote-device.json")
    );

    let paths = host.window_paths(&local);
    assert_eq!(paths.config_file, local.config_file);
    assert_eq!(paths.runtime_dir, local.runtime_dir);
    assert_eq!(paths.state_dir, host.dir().join("state"));
    assert_eq!(paths.cache_dir, host.dir().join("cache"));
    assert_eq!(paths.data_dir, host.dir().join("data"));
    // The window's look comes from this computer; its images and cache from the host's dir.
    assert_eq!(
        pled_harness_config::theme_dir(&paths),
        pled_harness_config::theme_dir(&local)
    );
    assert!(paths.images_dir().starts_with(host.dir()));

    assert!(matches!(
        RemoteHost::new(&local, "../etc"),
        Err(HostError::InvalidName(_))
    ));
}

#[test]
fn choosing_a_remote() {
    let home = tempfile::tempdir().unwrap();
    let local = Paths::under(home.path());

    // Nothing paired: the default name, to pair.
    let host = choose(&local, None).unwrap();
    assert_eq!(host.name(), DEFAULT_NAME);
    assert!(!host.is_paired().unwrap());
    assert!(paired_names(&local).unwrap().is_empty());

    // A name is taken as given, paired or not.
    assert_eq!(choose(&local, Some("vps")).unwrap().name(), "vps");
    assert_eq!(choose(&local, Some("  ")).unwrap().name(), DEFAULT_NAME);

    // One paired: that one.
    pair_on_disk(&local, "vps");
    std::fs::create_dir_all(remotes_dir(&local).join("half-done")).unwrap();
    assert_eq!(paired_names(&local).unwrap(), ["vps"]);
    assert_eq!(choose(&local, None).unwrap().name(), "vps");

    // Several: the caller has to name one.
    pair_on_disk(&local, "office");
    assert_eq!(paired_names(&local).unwrap(), ["office", "vps"]);
    match choose(&local, None) {
        Err(HostError::Ambiguous(names)) => assert_eq!(names, ["office", "vps"]),
        other => panic!("expected an ambiguity, got {other:?}"),
    }
    assert_eq!(choose(&local, Some("office")).unwrap().name(), "office");
}

#[test]
fn a_link_without_a_host_name_gets_a_free_one() {
    let home = tempfile::tempdir().unwrap();
    let local = Paths::under(home.path());
    assert_eq!(new_host(&local).unwrap().name(), DEFAULT_NAME);

    pair_on_disk(&local, DEFAULT_NAME);
    assert_eq!(new_host(&local).unwrap().name(), "default-2");

    pair_on_disk(&local, "default-2");
    pair_on_disk(&local, "vps");
    assert_eq!(new_host(&local).unwrap().name(), "default-3");
}

#[test]
fn a_device_name_is_never_blank() {
    assert!(!default_device_name().trim().is_empty());
}
