use super::{field, fill, scan_for, split_frontmatter};

#[test]
fn arguments_fill_their_placeholders_or_follow_the_body() {
    assert_eq!(
        fill("Review $ARGUMENTS now", "src/a.rs b"),
        "Review src/a.rs b now"
    );
    assert_eq!(
        fill("From $1 to $2, not $3.", "main dev"),
        "From main to dev, not ."
    );
    assert_eq!(
        fill("Plain body", "extra words"),
        "Plain body\n\nextra words"
    );
    assert_eq!(fill("Costs $5 or $x", ""), "Costs  or $x");
    assert_eq!(fill("Tail\n\n$ARGUMENTS", ""), "Tail");
}

#[test]
fn frontmatter_gives_description_and_hint() {
    let text = "---\ndescription: \"Review a file\"\nargument-hint: <path>\n---\nBody $1\n";
    let (front, body) = split_frontmatter(text);
    let front = front.expect("frontmatter");
    assert_eq!(field(front, "description"), Some("Review a file"));
    assert_eq!(field(front, "argument-hint"), Some("<path>"));
    assert_eq!(body, "Body $1\n");
    assert_eq!(
        split_frontmatter("no front\n---\n"),
        (None, "no front\n---\n")
    );
}

struct Dirs {
    _root: tempfile::TempDir,
    cwd: std::path::PathBuf,
    project: std::path::PathBuf,
    claude: std::path::PathBuf,
    global: std::path::PathBuf,
    paths: pled_harness_config::Paths,
}

fn dirs() -> Dirs {
    let root = tempfile::tempdir().expect("tempdir");
    let cwd = root.path().join("proj");
    let paths = pled_harness_config::Paths::under(&root.path().join("cfg"));
    let d = Dirs {
        project: cwd.join(".pled").join("commands"),
        claude: cwd.join(".claude").join("commands"),
        global: paths.commands_dir(),
        cwd,
        paths,
        _root: root,
    };
    for dir in [&d.project, &d.claude, &d.global] {
        std::fs::create_dir_all(dir).expect("mkdir");
    }
    d
}

/// Project files shadow global ones, descriptions fall back to the first
/// line, untypeable names are skipped, and `/init` is built in until a file
/// replaces it.
#[test]
fn a_scan_layers_project_over_global_and_keeps_init() {
    let d = dirs();
    std::fs::write(
        d.project.join("review.md"),
        "---\ndescription: project\n---\nReview $ARGUMENTS",
    )
    .unwrap();
    std::fs::write(d.global.join("review.md"), "global body").unwrap();
    std::fs::write(
        d.claude.join("plain.md"),
        "# Explain the build\nExplain it.",
    )
    .unwrap();
    std::fs::write(d.global.join("has space.md"), "skipped").unwrap();

    let list = scan_for(&d.paths, &d.cwd);
    let names: Vec<&str> = list.iter().map(|t| t.cmd.name.as_ref()).collect();
    assert_eq!(names, vec!["review", "plain", "init"]);
    assert_eq!(list[0].cmd.help, "project");
    assert_eq!(list[0].cmd.arg_hint, "[args]");
    assert_eq!(list[1].cmd.help, "Explain the build");
    assert_eq!(list[1].cmd.arg_hint, "");
    assert!(matches!(list[2].body, super::Body::Builtin(_)));

    std::fs::write(d.global.join("init.md"), "my init").unwrap();
    let list = scan_for(&d.paths, &d.cwd);
    let init = list.iter().find(|t| t.cmd.name == "init").expect("init");
    assert!(matches!(init.body, super::Body::File(_)));
}

/// A typed template sends its filled body as the user's message; one made
/// after the last scan works the first time it is typed.
#[test]
fn a_typed_template_is_sent_as_the_message() {
    let d = dirs();
    std::fs::write(d.project.join("t19-review.md"), "Review $ARGUMENTS").unwrap();
    let mut state: crate::state::ClientState =
        crate::state::ClientState::new(pled_harness_types::Config::default(), "0.1.0".into());
    state.paths = d.paths.clone();
    state.cwd = d.cwd.clone();

    let effects = crate::commands::execute(&mut state, "/t19-review  src/main.rs\nline two");
    assert_eq!(
        effects,
        vec![crate::commands::CommandEffect::Action(
            crate::action::Action::Send(pled_harness_types::Request::UserMessage {
                text: "Review src/main.rs\nline two".into(),
                images: Vec::new(),
                message_id: None,
                attachments: Vec::new(),
                files: Vec::new(),
            })
        )]
    );
}
