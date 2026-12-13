use super::*;

const HOME: &str = if cfg!(windows) {
    "C:/home/u"
} else {
    "/home/u"
};

fn vars() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("XDG_CACHE_HOME".into(), format!("{HOME}/.cache")),
        ("EMPTY".into(), String::new()),
        ("N".into(), "x".into()),
    ])
}

fn expand(raw: &str, allow_vars: bool, base: Option<&Path>) -> Result<PathBuf, ExpandError> {
    let vars = vars();
    expand_entry(
        raw,
        &ExpandCtx {
            home: Path::new(HOME),
            vars: &vars,
            allow_vars,
            base,
        },
    )
}

#[test]
fn tilde_forms() {
    assert_eq!(expand("~", true, None).unwrap(), Path::new(HOME));
    assert_eq!(
        expand("~/.cargo/git", true, None).unwrap(),
        Path::new(HOME).join(".cargo/git")
    );
    assert_eq!(
        expand("~/.ssh", false, None).unwrap(),
        Path::new(HOME).join(".ssh")
    );
}

#[test]
fn variables_expand_in_both_syntaxes() {
    assert_eq!(
        expand("$XDG_CACHE_HOME/pip", true, None).unwrap(),
        Path::new(HOME).join(".cache/pip")
    );
    assert_eq!(
        expand("${XDG_CACHE_HOME}/pip", true, None).unwrap(),
        Path::new(HOME).join(".cache/pip")
    );
    assert_eq!(
        expand("~/a/${N}y/$N", true, None).unwrap(),
        Path::new(HOME).join("a/xy/x")
    );
}

#[test]
fn unset_or_empty_variable_is_an_error_not_an_empty_string() {
    assert_eq!(
        expand("$NOPE/x", true, None),
        Err(ExpandError::UnsetVar("NOPE".to_owned()))
    );
    assert_eq!(
        expand("$EMPTY/x", true, None),
        Err(ExpandError::UnsetVar("EMPTY".to_owned()))
    );
    assert_eq!(expand("${N", true, None), Err(ExpandError::Unterminated));
}

#[test]
fn a_lone_dollar_is_literal() {
    assert_eq!(
        expand("~/a/$/b", true, None).unwrap(),
        Path::new(HOME).join("a/$/b")
    );
}

#[test]
fn project_files_may_not_read_the_environment() {
    let base = Path::new("/p");
    assert_eq!(
        expand("$XDG_CACHE_HOME/x", false, Some(base)),
        Err(ExpandError::VarsNotAllowed)
    );
}

#[test]
fn relative_entries_anchor_at_the_base_or_fail() {
    let base = Path::new("/p");
    assert_eq!(
        expand("vendor/x", false, Some(base)).unwrap(),
        Path::new("/p/vendor/x")
    );
    assert_eq!(
        expand("../sib", false, Some(base)).unwrap(),
        Path::new("/p/../sib")
    );
    assert_eq!(expand("vendor", false, None), Err(ExpandError::Relative));
}
