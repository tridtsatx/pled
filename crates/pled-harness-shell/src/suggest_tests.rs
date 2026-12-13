use super::*;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|n| (*n).to_string()).collect()
}

#[test]
fn close_names_come_first_and_far_ones_not_at_all() {
    let candidates = names(&["python", "python3", "pip", "grep", "egrep", "git"]);
    assert_eq!(closest("pyhon", candidates.clone()), names(&["python"]));
    assert_eq!(
        closest("pythn3", candidates.clone()),
        names(&["python3", "python"])
    );
    assert_eq!(closest("gerp", candidates.clone()), names(&["grep"]));
    assert_eq!(closest("cargo", candidates.clone()), Vec::<String>::new());
    // The name itself is no suggestion.
    assert_eq!(closest("git", names(&["git"])), Vec::<String>::new());
}

#[test]
fn edit_distance_counts_edits() {
    assert_eq!(edit_distance("kitten", "sitting"), 3);
    assert_eq!(edit_distance("gerp", "grep"), 1);
    assert_eq!(edit_distance("", "ab"), 2);
    assert_eq!(edit_distance("same", "same"), 0);
}
