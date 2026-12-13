use super::*;

#[test]
fn every_owner_listed_secret_is_denied() {
    let deny: Vec<_> = builtin_deny_read(HostOs::Linux).collect();
    for needed in [
        "~/.ssh",
        "~/.gnupg",
        "~/.aws",
        "~/.azure",
        "~/.config/gcloud",
        "~/.kube",
        "~/.docker/config.json",
        "~/.netrc",
        "~/.git-credentials",
        "~/.npmrc",
        "~/.yarnrc",
        "~/.config/gh",
        "~/.password-store",
        "~/.local/share/keyrings",
        "~/.mozilla",
        "~/.config/google-chrome",
    ] {
        assert!(deny.contains(&needed), "{needed}");
    }
}

#[test]
fn macos_adds_its_keychains_and_browsers() {
    let linux: Vec<_> = builtin_deny_read(HostOs::Linux).collect();
    let mac: Vec<_> = builtin_deny_read(HostOs::Macos).collect();
    assert!(mac.contains(&"~/Library/Keychains"));
    assert!(mac.contains(&"~/Library/Application Support/Google/Chrome"));
    assert!(!linux.contains(&"~/Library/Keychains"));
    assert!(mac.len() > linux.len());
}

#[test]
fn entries_are_anchored_and_the_etc_subset_is_not_all_of_etc() {
    for os in [HostOs::Linux, HostOs::Macos] {
        for entry in builtin_deny_read(os).chain(system_read_roots(os).iter().copied()) {
            assert!(entry.starts_with("~/") || entry.starts_with('/'), "{entry}");
        }
        assert!(!system_read_roots(os).contains(&"/etc"));
        assert!(!system_read_roots(os).contains(&"/"));
        assert!(!system_read_roots(os).contains(&"/home"));
    }
}

#[test]
fn no_secret_is_inside_a_visible_system_root() {
    for os in [HostOs::Linux, HostOs::Macos] {
        for deny in builtin_deny_read(os).filter(|d| d.starts_with('/')) {
            let covered = system_read_roots(os)
                .iter()
                .any(|root| std::path::Path::new(deny).starts_with(root));
            assert!(!covered, "{deny}");
        }
    }
}
