use super::*;

fn paths(items: &[&str]) -> Vec<PathBuf> {
    items.iter().map(PathBuf::from).collect()
}

#[test]
fn prune_drops_covered_entries_and_repeats_and_keeps_order() {
    let pruned = prune_covered(
        paths(&["/a/b/c", "/x", "/a/b", "/a/b", "/a/bc", "/x/y"]),
        false,
    );
    assert_eq!(pruned, paths(&["/x", "/a/b", "/a/bc"]));
}

#[test]
fn prune_keeps_the_first_of_identical_entries() {
    assert_eq!(
        prune_covered(paths(&["/a", "/a", "/a"]), false),
        paths(&["/a"])
    );
    assert!(prune_covered(Vec::new(), false).is_empty());
}

#[test]
fn prune_can_fold_case() {
    assert_eq!(
        prune_covered(paths(&["/Users/Me", "/users/me/x"]), true),
        paths(&["/Users/Me"])
    );
    assert_eq!(
        prune_covered(paths(&["/Users/Me", "/users/me/x"]), false),
        paths(&["/Users/Me", "/users/me/x"])
    );
}

#[test]
fn equivalent_spellings_keep_one_root_only_when_folding() {
    let roots = paths(&["/Users/Me", "/users/me", "/USERS/ME/sub", "/other"]);
    assert_eq!(
        prune_covered(roots.clone(), true),
        paths(&["/Users/Me", "/other"])
    );
    assert_eq!(prune_covered(roots.clone(), false), roots);
}

#[test]
fn dedup_keeps_the_first_occurrence() {
    let domains = ["b.com", "a.com", "b.com"].map(str::to_owned).to_vec();
    assert_eq!(dedup(domains), ["b.com", "a.com"]);
}

#[test]
fn warnings_read_as_sentences_and_quote_a_bounded_entry() {
    let env = crate::resolve::ResolveEnv {
        home: PathBuf::from("/home/u"),
        vars: Default::default(),
        os: crate::resolve::HostOs::Linux,
        own_secret_files: Vec::new(),
        own_protected_files: Vec::new(),
        own_read_dirs: Vec::new(),
    };
    let mut lists = Lists::new(&env, Path::new("/p"));
    let long = format!("rel/{}", "a".repeat(1000));
    assert!(
        lists
            .paths(&[long], EntryOrigin::Config, "allow_write")
            .is_empty()
    );
    let text = lists.warnings[0].to_string();
    assert!(
        text.starts_with("[sandbox]: ignored allow_write entry 'rel/aaa"),
        "{text}"
    );
    assert!(text.len() < 400, "{}", text.len());
}
