use super::*;

#[test]
fn lazy_compiles_on_first_use_and_clones_share_the_program() {
    let re = LazyRegex::lazy(r"(?-u:\b)foo\s*\(");
    let copy = re.clone();
    assert!(!re.is_compiled());
    assert!(re.is_match("a foo (1)"));
    assert!(copy.is_compiled(), "the clone shares the cell");
    assert!(re.same_program(&copy));
    assert_eq!(re.match_starts("foo( foo(").collect::<Vec<_>>(), [0, 5]);
}

#[test]
fn eager_reports_a_bad_pattern_and_lazy_never_matches_it() {
    assert!(LazyRegex::eager("(").is_err());
    let bad = LazyRegex::lazy("(");
    assert!(!bad.is_match("("));
    assert_eq!(bad.match_starts("(").count(), 0);
    assert!(bad.compiled().is_err());
}

#[test]
fn ascii_word_boundary_keeps_code_semantics_and_ignores_unicode_neighbours() {
    let re = LazyRegex::lazy(r"(?-u:\b)unwrap\(");
    assert!(re.is_match("x.unwrap()"));
    assert!(re.is_match("unwrap()"));
    assert!(!re.is_match("my_unwrap()"));
    // Unicode letters are not word characters here: `éunwrap(` has a boundary.
    // Identifiers with non-ASCII letters are the only place this differs from `\b`.
    assert!(re.is_match("éunwrap()"));
}
