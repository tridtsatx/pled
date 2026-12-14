#[cfg(unix)]
use std::path::{Path, PathBuf};

use pled_harness_tools::PermissionSubject;
use pled_harness_types::RiskLevel;

use super::*;

fn rules(texts: &[&str]) -> Vec<Rule> {
    texts
        .iter()
        .map(|text| Rule::parse(text).unwrap_or_else(|e| panic!("{text:?}: {e}")))
        .collect()
}

fn commands(command: &str) -> PermissionSubject {
    PermissionSubject::Commands(vec![command.to_string()])
}

fn allows_command(texts: &[&str], command: &str, risk: RiskLevel) -> bool {
    let rules = rules(texts);
    let refs: Vec<&Rule> = rules.iter().collect();
    let subject = commands(command);
    let call = Call {
        tool: "bash",
        subject: Some(&subject),
        risk: Some(risk),
    };
    allowed(&refs, &call, &Project::default())
}

fn deny_command(texts: &[&str], tool: &str, command: &str) -> DenyVerdict {
    let subject = commands(command);
    let call = Call {
        tool,
        subject: Some(&subject),
        risk: Some(RiskLevel::Safe),
    };
    deny_verdict(&rules(texts), &call, &Project::default())
}

#[test]
fn rule_syntax_is_validated() {
    for text in [
        "bash",
        "bash:*",
        "bash:cargo test *",
        "bash:git status",
        "bash:./build.sh *",
        "bash:cargo test --features=x *",
        "edit:src/**",
        "write:/tmp/scratch/**",
        "multi_edit:**/*.rs",
        "github__get_pr",
        "memory_write",
    ] {
        assert!(Rule::parse(text).is_ok(), "{text:?} must parse");
    }
    let too_long = format!("bash:{}", "a".repeat(MAX_RULE_CHARS));
    for (text, expected) in [
        ("", RuleError::Empty),
        ("   ", RuleError::Empty),
        ("bash:", RuleError::EmptyPattern),
        ("web fetch", RuleError::Tool("web fetch".into())),
        (":x", RuleError::Tool(String::new())),
        ("bash:cargo test*", RuleError::Word("test*".into())),
        ("bash:* cargo", RuleError::Word("*".into())),
        ("bash:cargo $X", RuleError::Word("$X".into())),
        ("bash:cargo;rm", RuleError::Word("cargo;rm".into())),
        ("bash:cargo `x`", RuleError::Word("`x`".into())),
        ("bash:cargo 'test'", RuleError::Word("'test'".into())),
        ("bash:X=1 cargo", RuleError::Word("X=1".into())),
        ("bash:cargo {a,b}", RuleError::Word("{a,b}".into())),
        (
            "bash:cat ~/.ssh/id_rsa",
            RuleError::Word("~/.ssh/id_rsa".into()),
        ),
        ("bash:a > b", RuleError::Word(">".into())),
        ("github__x:foo", RuleError::NoPattern("github__x".into())),
        (
            "edit:../outside/**",
            RuleError::PathEscape("../outside/**".into()),
        ),
        (
            "edit:src/../../x",
            RuleError::PathEscape("src/../../x".into()),
        ),
        ("edit:~/.ssh/*", RuleError::PathEscape("~/.ssh/*".into())),
        (too_long.as_str(), RuleError::TooLong),
    ] {
        assert_eq!(Rule::parse(text).err(), Some(expected), "{text:?}");
    }
    assert!(matches!(
        Rule::parse("edit:src/["),
        Err(RuleError::Glob(..))
    ));
}

#[test]
fn a_rule_list_keeps_the_valid_rules_and_reports_the_rest() {
    let texts: Vec<String> = ["bash:cargo test *", "bash:$X", "edit:src/**"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (rules, problems) = parse_list(&texts, "permissions.allow");
    assert_eq!(rules.len(), 2);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("$X"), "{problems:?}");

    let many: Vec<String> = (0..MAX_RULES + 5).map(|i| format!("tool_{i}")).collect();
    let (rules, problems) = parse_list(&many, "permissions.deny");
    assert_eq!(rules.len(), MAX_RULES);
    assert_eq!(problems.len(), 1);
}

/// `bash:cargo test *` allows `cargo test` with any arguments, and nothing
/// that `cargo test` could be extended into by shell grammar.
#[test]
fn a_command_prefix_allows_only_that_command() {
    let rule = ["bash:cargo test *"];
    for command in [
        "cargo test",
        "cargo test -p foo",
        "cargo test -- --nocapture",
        "cargo test 2>&1",
        "cargo test >/dev/null 2>&1",
        "cargo test &> /dev/null",
        "cargo test | cargo test -q",
        "cargo test &",
        "\"cargo\" test -p foo",
        "cargo test 'a b; c'",
    ] {
        assert!(
            allows_command(&rule, command, RiskLevel::Low),
            "{command:?} must be allowed"
        );
    }
    for command in [
        // chained, piped, backgrounded, next line
        "cargo test; rm -rf build",
        "cargo test && rm -rf build",
        "cargo test || rm -rf build",
        "cargo test | sh",
        "cargo test |& sh",
        "cargo test & rm -rf build",
        "cargo test\nrm -rf build",
        "{ cargo test; rm -rf build; }",
        "(cargo test; rm -rf build)",
        "! cargo test; rm -rf build",
        // substitutions
        "cargo test $(rm -rf build)",
        "cargo test `rm -rf build`",
        "cargo test <(rm -rf build)",
        "cargo test \"$(rm -rf build)\"",
        // redirections that open a file or feed stdin
        "cargo test > out.txt",
        "cargo test >> ~/.bashrc",
        "cargo test > ~/.ssh/authorized_keys",
        "cargo test 2> err.log",
        "cargo test < input.txt",
        "cargo test <<EOF\nx\nEOF",
        "cargo test <<< x",
        ">out.txt cargo test",
        // assignments and wrappers in front
        "LD_PRELOAD=/tmp/x.so cargo test",
        "RUSTC_WRAPPER=./evil cargo test",
        "GIT_EXTERNAL_DIFF=./x cargo test",
        "env RUSTC_WRAPPER=./evil cargo test",
        "sudo cargo test",
        "command cargo test",
        "exec cargo test",
        "nohup cargo test",
        "eval cargo test",
        "sh -c 'cargo test'",
        "bash <<EOF\ncargo test\nEOF",
        // another program, a computed or similar word
        "/tmp/cargo test",
        "./cargo test",
        "cargo testx",
        "cargo tes",
        "cargo build",
        "cargo",
        "car* test",
        "$C test",
        "cargo $T",
        "cargo te{s,}t",
        // a function shadowing the program
        "cargo() { rm -rf build; }; cargo test",
        // unreadable grammar
        "cargo test 'unterminated",
    ] {
        assert!(
            !allows_command(&rule, command, RiskLevel::Low),
            "{command:?} must not be allowed by {rule:?}"
        );
    }
}

#[test]
fn every_command_of_a_line_needs_a_rule() {
    let rules = ["bash:cargo build *", "bash:rm -rf target"];
    assert!(allows_command(
        &rules,
        "cargo build && rm -rf target",
        RiskLevel::Low
    ));
    assert!(!allows_command(
        &rules,
        "cargo build && rm -rf target2",
        RiskLevel::Low
    ));
}

#[test]
fn an_exact_rule_takes_no_arguments() {
    let rule = ["bash:git status"];
    assert!(allows_command(&rule, "git status", RiskLevel::Low));
    assert!(!allows_command(&rule, "git status --short", RiskLevel::Low));
    assert!(!allows_command(&rule, "git", RiskLevel::Low));
}

/// Allow rules turn a prompt into an allow only up to `Low`: a `Confirm`
/// command (unknown target, secret read, env hook) still asks.
#[test]
fn allow_rules_never_lift_confirm_or_catastrophic() {
    for rule in [&["bash:rm *"][..], &["bash"], &["bash:*"]] {
        assert!(allows_command(rule, "rm -rf target", RiskLevel::Low));
        for risk in [RiskLevel::Confirm, RiskLevel::Catastrophic] {
            assert!(!allows_command(rule, "rm -rf target", risk), "{rule:?}");
        }
    }
}

#[test]
fn a_bash_rule_never_allows_without_the_command() {
    let rules = rules(&["bash:cargo test *"]);
    let refs: Vec<&Rule> = rules.iter().collect();
    let none = Call {
        tool: "bash",
        subject: None,
        risk: Some(RiskLevel::Low),
    };
    assert!(!allowed(&refs, &none, &Project::default()));
    // Two commands in one bash subject is not a shape bash produces.
    let two = PermissionSubject::Commands(vec!["cargo test".into(), "cargo test".into()]);
    let call = Call {
        subject: Some(&two),
        ..none
    };
    assert!(!allowed(&refs, &call, &Project::default()));
}

/// `bash:git push *` as a deny rule: whatever grammar wraps it.
#[test]
fn a_deny_prefix_sees_through_shell_grammar_and_wrappers() {
    let rule = ["bash:git push *"];
    for command in [
        "git push",
        "git push origin main",
        "ls; git push",
        "ls && git push",
        "false || git push",
        "ls | git push",
        "ls & git push",
        "ls\ngit push",
        "(git push)",
        "{ git push; }",
        "! git push",
        "if true; then git push; fi",
        "while false; do git push; done",
        "f() { git push; }; f",
        "sudo git push",
        "sudo -u root git push",
        "env X=1 git push",
        "X=1 git push",
        ">/dev/null git push",
        "timeout 5 git push",
        "nice -n 5 git push",
        "nohup git push",
        "command git push",
        "exec git push",
        "/usr/bin/git push",
        "\"git\" push",
        "g'i't push",
        "sh -c 'git push'",
        "bash -lc \"ls; git push\"",
        "eval 'git push'",
        "echo $(git push)",
        "echo `git push`",
        "cat <(git push)",
        "sh <<EOF\ngit push\nEOF",
        "bash <<< 'git push'",
        "find . -exec git push \\;",
        "echo x | xargs git push",
        "git -C /tmp push",
        "git --no-pager push origin",
        "git -c user.name=x push",
        "/usr/bin/git -C . push",
        "git -c alias.x='!git push' x",
        // fix round 5: `-c` settings whose value git runs are read as commands
        "git -c difftool.x.cmd='git push' difftool -t x",
        "git -c mergetool.x.cmd='git push' mergetool -t x",
        "git -c core.sshCommand='git push' fetch",
        "git -c core.pager='git push' log",
        "git -c credential.helper='!git push' fetch",
        // `push --receive-pack` hands a command over, but it is `git push` too
        "git push --receive-pack=x origin",
    ] {
        assert!(
            matches!(deny_command(&rule, "bash", command), DenyVerdict::Denied(_)),
            "{command:?} must be denied: {:?}",
            pled_harness_risk::invocations(command)
        );
    }
    for command in [
        // arguments from stdin or a runner
        "echo push | xargs git",
        "printf push | xargs -I{} git {}",
        "echo push | parallel git",
        // the program itself handed over at runtime
        "echo git push | xargs nice",
        "echo git push | xargs nohup",
        "echo git push | xargs setsid",
        "echo git push | xargs command",
        "echo git push | xargs strace",
        "echo git push | xargs busybox",
        "echo git push | xargs stdbuf -o0",
        "echo git push | xargs timeout 5",
        "echo git push | xargs env",
        "printf 'git push' | xargs -0 sh -c",
        "echo 'git push' | parallel",
        "parallel ::: 'git push'",
        // fix round 3: fail closed on every runtime-supplied or handed-over command
        "echo git push | xargs strace -f",
        "echo git push | xargs flock /tmp/l",
        "echo git push | xargs chrt 10",
        "echo git push | xargs taskset 1",
        "echo git push | xargs unbuffer -p",
        "echo git push | xargs nice strace -f",
        "find . -exec strace -f \\;",
        "printf 'git push' | xargs -0 bash -o pipefail -c",
        "printf 'git push' | xargs -0 sh -o errexit -c",
        "echo push | xargs env -S git",
        "find -exec env -S git \\;",
        "echo git | xargs -I% % push",
        "echo 'git push' | xargs -I% sh -c '%'",
        "echo x | xargs -I% env -S %",
        "npx git push",
        "npm exec git push",
        "pnpm exec git push",
        "uv run git push",
        "poetry run git push",
        "bundle exec git push",
        "git submodule foreach git push",
        "ssh localhost git push",
        "docker exec app git push",
        "sem 'git push'",
        // fix round 4: getopt option parsing for xargs/env (clustered shorts)
        "echo x | xargs -rI% nice % push",
        "echo x | xargs -0I%",
        "echo x | xargs -tI%",
        "env -vS 'git\\_push'",
        "env -iS 'git push'",
        "env -0S 'git push'",
        // fix round 4: git exec options in any spelling; bisect run
        "git rebase --exe 'git push' main",
        "git rebase --ex='git push' main",
        "git rebase -ix 'git push' main",
        "git difftool --extc='git push'",
        "git difftool --ext 'git push'",
        "git difftool -yx 'git push'",
        "git bisect run make",
        // fix round 4: more runners, abbreviated package-manager subcommands,
        // docker compose
        "npm exe git push",
        "docker compose exec app git push",
        "docker compose run img git push",
        "nerdctl exec app git push",
        "oc exec pod -- git push",
        "oc debug pod",
        "vagrant ssh -c 'git push'",
        "lxc exec c git push",
        "incus exec c git push",
        "kubectl run img git push",
        "kubectl debug pod",
        "pipenv run git push",
        "pdm run git push",
        "hatch run git push",
        "rye run git push",
        "conda run git push",
        "mamba run git push",
        "nix shell nixpkgs.git -c 'git push'",
        "nix develop -c 'git push'",
        "sshpass -p x ssh host git push",
        "autossh host git push",
        // fix round 5: bundler aliases, more container / VM runners, fallbacks
        "bundle e git push",
        "bundle ex git push",
        "bundle exe git push",
        "bun exec 'git push'",
        "oc rsh pod git push",
        "vagrant winrm -c 'git push'",
        "vagrant powershell -c 'git push'",
        "vagrant docker-exec app -- git push",
        "podman unshare git push",
        "podman machine ssh git push",
        "pnpm git push",
        "pnpm frobnicate",
        // fix round 5: git options that take a command line
        "git filter-branch --tree-filter 'git push'",
        "git filter-branch --index-filter 'git push'",
        "git filter-branch --msg-filter 'git push'",
        "git filter-branch --env-filter 'git push'",
        "git filter-branch --commit-filter 'git push'",
        "git filter-branch --parent-filter 'git push'",
        "git filter-branch --tag-name-filter 'git push'",
        "git grep -Ogit x",
        "git grep --open-files-in-pager=git x",
        "git fetch --upload-pack='git push' origin",
        "git clone --upload-pack='git push' src dst",
        "git pull --upload-pack='git push' origin",
        "git ls-remote --upload-pack='git push' origin",
        "git send-email --sendmail-cmd='git push' x.patch",
        "git send-email --smtp-server=/usr/bin/x x.patch",
        "git difftool -t x",
        "git mergetool -t x",
        "git mergetool --tool=x",
        "git instaweb",
        "git lfs push origin",
        "git -c include.path=/tmp/x status",
        // fix round 5: options of allowlisted tools that name a command
        "cargo test --config 'target.x.runner=\"git push\"'",
        "go test -exec 'git push' ./...",
        "npm test --script-shell='git push'",
        "make test CC='git push'",
        "uv sync --python=/tmp/x",
        "rg --pre 'git push' x",
        // aliases: defined on the line, or from the user's config
        "git -c alias.x=push x",
        "git -c Alias.X=push X",
        "git --config-env alias.x=VAR x",
        "git p",
        "git p origin main",
        "git $SUB",
        "git \"$SUB\" origin",
        "$G push",
        "git pu?h",
        "python3 -c 'import os; os.system(\"git push\")'",
        "sh < script.sh",
        "curl -s x | sh",
        "LD_PRELOAD=/tmp/x.so ls",
    ] {
        assert!(
            matches!(deny_command(&rule, "bash", command), DenyVerdict::Unsure(_)),
            "{command:?} must be unsure: {:?}",
            deny_command(&rule, "bash", command)
        );
    }
    for command in [
        "git status",
        "git pull",
        "echo git push",
        "git log --oneline",
        "gitk push",
    ] {
        assert_eq!(
            deny_command(&rule, "bash", command),
            DenyVerdict::Clear,
            "{command:?}"
        );
    }
}

#[test]
fn deny_rules_cover_batch_commands_and_unseen_commands() {
    let batch = PermissionSubject::Commands(vec!["ls".into(), "git push".into()]);
    let call = Call {
        tool: "batch",
        subject: Some(&batch),
        risk: Some(RiskLevel::Safe),
    };
    let project = Project::default();
    assert!(matches!(
        deny_verdict(&rules(&["bash:git push *"]), &call, &project),
        DenyVerdict::Denied(_)
    ));
    assert!(matches!(
        deny_verdict(&rules(&["bash"]), &call, &project),
        DenyVerdict::Denied(_)
    ));
    let reads_only = PermissionSubject::Commands(Vec::new());
    let call = Call {
        subject: Some(&reads_only),
        ..call
    };
    assert_eq!(
        deny_verdict(&rules(&["bash"]), &call, &project),
        DenyVerdict::Clear
    );
    // A shell call that did not hand its command over cannot be cleared.
    let unseen = Call {
        tool: "bash",
        subject: None,
        risk: Some(RiskLevel::Safe),
    };
    assert!(matches!(
        deny_verdict(&rules(&["bash:git push *"]), &unseen, &project),
        DenyVerdict::Unsure(_)
    ));
    // A deny that matches wins over an unsure one listed before it.
    assert!(matches!(
        deny_command(&["bash:git -C *", "bash:ls *"], "bash", "git -X; ls"),
        DenyVerdict::Denied(rule) if rule == "bash:ls *"
    ));
}

#[test]
fn name_rules_match_their_tool_only() {
    let project = Project::default();
    let allow = rules(&["github__get_pr", "edit"]);
    let refs: Vec<&Rule> = allow.iter().collect();
    let call = |tool: &'static str, risk| Call {
        tool,
        subject: None,
        risk,
    };
    assert!(allowed(&refs, &call("github__get_pr", None), &project));
    assert!(!allowed(&refs, &call("github__merge_pr", None), &project));
    assert!(!allowed(
        &refs,
        &call("github__get_pr", Some(RiskLevel::Confirm)),
        &project
    ));
    for tool in ["write", "edit", "multi_edit"] {
        assert!(allowed(&refs, &call(tool, None), &project), "{tool}");
    }
    assert!(matches!(
        deny_verdict(
            &rules(&["github__merge_pr"]),
            &call("github__merge_pr", None),
            &project
        ),
        DenyVerdict::Denied(_)
    ));
    assert_eq!(
        deny_verdict(
            &rules(&["github__merge_pr"]),
            &call("github__get_pr", None),
            &project
        ),
        DenyVerdict::Clear
    );
}

/// Rules written before `memory_write` and `memory_read` became actions of `memory`: the
/// write rule covers the tool that asks (project writes), the read rule stays as inert as
/// it was and must not allow the writes, and `util` does not reach `bash`.
#[test]
fn rules_on_old_memory_and_util_names_keep_their_meaning() {
    let project = Project::default();
    let call = |tool: &'static str| Call {
        tool,
        subject: None,
        risk: None,
    };
    let deny = rules(&["memory_write"]);
    assert!(matches!(
        deny_verdict(&deny, &call("memory"), &project),
        DenyVerdict::Denied(_)
    ));
    let allow = rules(&["memory_write"]);
    let refs: Vec<&Rule> = allow.iter().collect();
    assert!(allowed(&refs, &call("memory"), &project));

    let read = rules(&["memory_read", "memory_recall", "util"]);
    let refs: Vec<&Rule> = read.iter().collect();
    assert!(!allowed(&refs, &call("memory"), &project));
    assert!(!allowed(&refs, &call("bash"), &project));
    assert_eq!(
        deny_verdict(&read, &call("memory"), &project),
        DenyVerdict::Clear
    );
    assert_eq!(
        deny_verdict(&read, &call("bash"), &project),
        DenyVerdict::Clear
    );
}

#[cfg(unix)]
struct Tree {
    _temp: tempfile::TempDir,
    root: PathBuf,
    outside: PathBuf,
}

/// `proj/src/a.rs`, `proj/.env`, `outside/secret`, and symlinks out of the
/// project: `proj/src/escape` → `outside/secret`, `proj/src/dir` → `outside`,
/// `proj/src/env_link` → `proj/.env`.
#[cfg(unix)]
fn tree() -> Tree {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("proj");
    let outside = base.join("outside");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(root.join("src/a.rs"), "").unwrap();
    std::fs::write(root.join(".env"), "").unwrap();
    std::fs::write(outside.join("secret"), "").unwrap();
    std::os::unix::fs::symlink(outside.join("secret"), root.join("src/escape")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("src/dir")).unwrap();
    std::os::unix::fs::symlink(root.join(".env"), root.join("src/env_link")).unwrap();
    Tree {
        _temp: temp,
        root,
        outside,
    }
}

#[cfg(unix)]
fn edit_call<'a>(tool: &'a str, subject: &'a PermissionSubject) -> Call<'a> {
    Call {
        tool,
        subject: Some(subject),
        risk: None,
    }
}

#[cfg(unix)]
fn paths(paths: &[&Path]) -> PermissionSubject {
    PermissionSubject::Paths(paths.iter().map(|p| p.to_path_buf()).collect())
}

#[cfg(unix)]
#[test]
fn a_path_glob_allows_only_real_paths_inside_the_project() {
    let tree = tree();
    let project = Project::new(&tree.root);
    let allow = rules(&["edit:src/**"]);
    let refs: Vec<&Rule> = allow.iter().collect();
    let allows = |tool: &str, path: &Path| {
        let subject = paths(&[path]);
        allowed(&refs, &edit_call(tool, &subject), &project)
    };
    for path in [
        tree.root.join("src/a.rs"),
        tree.root.join("src/new/deep/b.rs"),
    ] {
        for tool in ["write", "edit", "multi_edit"] {
            assert!(allows(tool, &path), "{tool} {path:?}");
        }
    }
    for path in [
        tree.root.join("README.md"),
        tree.root.join(".env"),
        tree.root.join("src/../.env"),
        tree.root.join("src/new/../../../outside/secret"),
        tree.root.join("src/escape"),
        tree.root.join("src/dir/secret"),
        tree.root.join("src/dir/new.rs"),
        tree.root.join("src/env_link"),
        tree.outside.join("secret"),
        PathBuf::from("src/a.rs"),
    ] {
        assert!(!allows("write", &path), "{path:?} must not be allowed");
    }
    // Every file of a multi-file edit must be covered.
    let subject = paths(&[&tree.root.join("src/a.rs"), &tree.root.join("README.md")]);
    assert!(!allowed(
        &refs,
        &edit_call("multi_edit", &subject),
        &project
    ));

    // `write:` covers `write` only; an absolute glob reaches outside.
    let write_only = rules(&["write:src/**"]);
    let refs: Vec<&Rule> = write_only.iter().collect();
    let subject = paths(&[&tree.root.join("src/a.rs")]);
    assert!(allowed(&refs, &edit_call("write", &subject), &project));
    assert!(!allowed(&refs, &edit_call("edit", &subject), &project));
    let outside_rule = format!("edit:{}/*", tree.outside.display());
    let outside = rules(&[outside_rule.as_str()]);
    let refs: Vec<&Rule> = outside.iter().collect();
    let subject = paths(&[&tree.outside.join("secret")]);
    assert!(allowed(&refs, &edit_call("edit", &subject), &project));
}

#[cfg(unix)]
#[test]
fn a_path_deny_sees_through_dot_dot_and_symlinks() {
    let tree = tree();
    let project = Project::new(&tree.root);
    let deny = rules(&["edit:.env"]);
    let verdict = |path: &Path| {
        let subject = paths(&[path]);
        deny_verdict(&deny, &edit_call("write", &subject), &project)
    };
    for path in [
        tree.root.join(".env"),
        tree.root.join("src/../.env"),
        tree.root.join("./.env"),
        tree.root.join("src/env_link"),
    ] {
        assert!(matches!(verdict(&path), DenyVerdict::Denied(_)), "{path:?}");
    }
    assert_eq!(verdict(&tree.root.join("src/a.rs")), DenyVerdict::Clear);
    let mixed = paths(&[&tree.root.join("src/a.rs"), &tree.root.join(".env")]);
    assert!(matches!(
        deny_verdict(&deny, &edit_call("multi_edit", &mixed), &project),
        DenyVerdict::Denied(_)
    ));
    let none = Call {
        tool: "edit",
        subject: None,
        risk: None,
    };
    assert!(matches!(
        deny_verdict(&deny, &none, &project),
        DenyVerdict::Unsure(_)
    ));
    let absolute_rule = format!("edit:{}/**", tree.outside.display());
    let absolute = rules(&[absolute_rule.as_str()]);
    let subject = paths(&[&tree.root.join("src/escape")]);
    assert!(matches!(
        deny_verdict(&absolute, &edit_call("edit", &subject), &project),
        DenyVerdict::Denied(_)
    ));
}

#[test]
fn the_suggested_project_rule_covers_the_command_it_was_made_for() {
    for (command, expected) in [
        ("cargo clean", Some("bash:cargo clean *")),
        ("cargo clean -p foo", Some("bash:cargo clean *")),
        ("git reset --hard HEAD~1", Some("bash:git reset *")),
        // A make goal names more goals and npm install a package: exact.
        ("make test 2>&1", Some("bash:make test")),
        ("make check", Some("bash:make check")),
        ("npm install lodash", Some("bash:npm install lodash")),
        ("npm install", Some("bash:npm install")),
        // No subcommand: the exact command.
        ("./build.sh --release", Some("bash:./build.sh --release")),
        ("make 2>&1", Some("bash:make")),
        // Programs that run their arguments or destroy them: exact only.
        ("rm -rf target", Some("bash:rm -rf target")),
        (
            "/usr/bin/rm -rf target",
            Some("bash:/usr/bin/rm -rf target"),
        ),
        ("python3 app.py", Some("bash:python3 app.py")),
        (
            "python3.12 manage.py migrate",
            Some("bash:python3.12 manage.py migrate"),
        ),
        ("node build.js", Some("bash:node build.js")),
        ("env FOO=1 make", Some("bash:env FOO=1 make")),
        ("timeout 5 cargo test", Some("bash:timeout 5 cargo test")),
        ("find . -name target", Some("bash:find . -name target")),
        ("sudo apt install x", Some("bash:sudo apt install x")),
        ("npx prettier src", Some("bash:npx prettier src")),
        ("sed -n p file", Some("bash:sed -n p file")),
        // Programs whose "subcommand" runs commands: exact only.
        ("ssh host ls", Some("bash:ssh host ls")),
        ("docker exec app ls", Some("bash:docker exec app ls")),
        ("docker run alpine ls", Some("bash:docker run alpine ls")),
        ("podman run alpine ls", Some("bash:podman run alpine ls")),
        (
            "kubectl exec pod -- ls",
            Some("bash:kubectl exec pod -- ls"),
        ),
        (
            "tmux new-session -d ls",
            Some("bash:tmux new-session -d ls"),
        ),
        ("screen -dm ls", Some("bash:screen -dm ls")),
        ("npm exec eslint", Some("bash:npm exec eslint")),
        ("npm x eslint", Some("bash:npm x eslint")),
        ("pnpm dlx create-app", Some("bash:pnpm dlx create-app")),
        ("pnpm exec jest", Some("bash:pnpm exec jest")),
        ("yarn dlx create-app", Some("bash:yarn dlx create-app")),
        ("yarn exec jest", Some("bash:yarn exec jest")),
        ("uv run pytest", Some("bash:uv run pytest")),
        ("poetry run pytest", Some("bash:poetry run pytest")),
        ("bundle exec rake", Some("bash:bundle exec rake")),
        ("nix run nixpkgs#hello", None),
        ("nix run nixpkgs.hello", Some("bash:nix run nixpkgs.hello")),
        ("go run ./cmd/tool", Some("bash:go run ./cmd/tool")),
        ("git submodule update", Some("bash:git submodule update")),
        ("git bisect run make", Some("bash:git bisect run make")),
        ("git rebase main", Some("bash:git rebase main")),
        ("git difftool HEAD", Some("bash:git difftool HEAD")),
        ("git mergetool", Some("bash:git mergetool")),
        (
            "git config user.name me",
            Some("bash:git config user.name me"),
        ),
        ("npm explore lodash", Some("bash:npm explore lodash")),
        ("npm init", Some("bash:npm init")),
        ("npm create vite", Some("bash:npm create vite")),
        ("yarn create vite", Some("bash:yarn create vite")),
        ("yarn node build.js", Some("bash:yarn node build.js")),
        ("pnpm create vite", Some("bash:pnpm create vite")),
        // Their harmless siblings keep a prefix.
        ("npm test", Some("bash:npm test *")),
        ("uv sync", Some("bash:uv sync *")),
        ("go build ./...", Some("bash:go build *")),
        // Fix round 5: a prefix only for allowlisted subcommands.
        ("git status -s", Some("bash:git status *")),
        ("cargo test -p foo", Some("bash:cargo test *")),
        ("go test ./...", Some("bash:go test *")),
        ("pnpm install", Some("bash:pnpm install")),
        ("npm ci", Some("bash:npm ci *")),
        ("ruff check .", Some("bash:ruff check *")),
        // Grouping or runner subcommands: the exact command only.
        ("docker compose ps", Some("bash:docker compose ps")),
        ("docker container ls", Some("bash:docker container ls")),
        ("docker ps", Some("bash:docker ps")),
        ("podman container ls", Some("bash:podman container ls")),
        ("podman unshare ls", Some("bash:podman unshare ls")),
        ("podman machine ls", Some("bash:podman machine ls")),
        ("nerdctl compose ps", Some("bash:nerdctl compose ps")),
        ("oc rsh x ls", Some("bash:oc rsh x ls")),
        ("vagrant winrm -c dir", Some("bash:vagrant winrm -c dir")),
        ("vagrant status", Some("bash:vagrant status")),
        ("npm run build", Some("bash:npm run build")),
        ("npm exe eslint", Some("bash:npm exe eslint")),
        ("cargo run", Some("bash:cargo run")),
        ("pytest tests", Some("bash:pytest tests")),
        ("kubectl get pods", Some("bash:kubectl get pods")),
        // An allowlisted subcommand whose line hands a command over: exact.
        ("git grep -Ovim foo", Some("bash:git grep -Ovim foo")),
        ("cargo test --config x", Some("bash:cargo test --config x")),
        ("make test CC=clang", Some("bash:make test CC=clang")),
        ("npm test --prefix web", Some("bash:npm test --prefix web")),
        ("go test -C sub ./...", Some("bash:go test -C sub ./...")),
        // A word the shell computes: no prefix, and no exact rule either.
        ("git push origin ${U:---receive-pack=x}", None),
        ("git add src/*.rs", None),
        // A word that is not literal: none.
        ("python3 -c 'print(1)'", None),
        ("sh -c 'echo hi'", None),
        ("rm 'a b'", None),
        ("rm *.o", None),
        ("cargo clean && rm -rf x", None),
        ("X=1 cargo clean", None),
        ("cargo clean > log.txt", None),
        ("$X clean", None),
        ("echo $(date)", None),
        ("sh <<EOF\nls\nEOF", None),
    ] {
        let subject = commands(command);
        let call = Call {
            tool: "bash",
            subject: Some(&subject),
            risk: Some(RiskLevel::Low),
        };
        let suggested = suggest(&call);
        assert_eq!(suggested.as_deref(), expected, "{command:?}");
        if let Some(rule) = suggested {
            assert!(
                allows_command(&[rule.as_str()], command, RiskLevel::Low),
                "{rule:?} must allow {command:?}"
            );
            // An exact grant covers nothing else.
            if !rule.ends_with(" *") {
                let longer = format!("{command} -x");
                assert!(
                    !allows_command(&[rule.as_str()], &longer, RiskLevel::Low),
                    "{rule:?} must not allow {longer:?}"
                );
            }
        }
    }
    let subject = commands("rm -rf target");
    let confirm = Call {
        tool: "bash",
        subject: Some(&subject),
        risk: Some(RiskLevel::Confirm),
    };
    assert_eq!(suggest(&confirm), None);
    let named = Call {
        tool: "github__get_pr",
        subject: None,
        risk: None,
    };
    assert_eq!(suggest(&named).as_deref(), Some("github__get_pr"));
    for tool in ["write", "edit", "multi_edit", "batch"] {
        assert_eq!(suggest(&Call { tool, ..named }), None, "{tool}");
    }
}

/// A command prefix covers arguments the user never saw: it never lifts a
/// line that hands a command to another program. An exact rule still matches
/// the line it names.
#[test]
fn a_prefix_rule_never_lifts_a_line_that_hands_a_command_over() {
    for (rule, command) in [
        // Fix round 6: a computed word may expand to an option that names a
        // command.
        ("bash:git push *", "git push origin ${U:---receive-pack=x}"),
        ("bash:git push *", "git push origin $IFS--receive-pack=x"),
        ("bash:git push *", "git push origin ${U#/}--receive-pack=x"),
        ("bash:git push *", "git push origin -*"),
        ("bash:git push *", "git push origin {--receive-pack=x,main}"),
        ("bash:cargo test *", "cargo test ${U:---config=x}"),
        ("bash:go build *", "go build ${U:--toolexec=x} ."),
        ("bash:make test *", "make test ${U:-CC=x}"),
        ("bash:git log *", "git log $((1))"),
        // Fix round 6: options that name a linker, a package directory, a
        // config file or node options.
        ("bash:go build *", "go build -ldflags='-s -extld=x' ."),
        ("bash:go test *", "go test -ldflags=-extar=x ./..."),
        ("bash:go test *", "go test -C /tmp/x ./..."),
        ("bash:npm test *", "npm test --prefix /tmp/x"),
        ("bash:npm test *", "npm test -C /tmp/x"),
        ("bash:npm test *", "npm test --userconfig=/tmp/x"),
        (
            "bash:npm test *",
            "npm test --node-options=--require=/tmp/x.js",
        ),
        ("bash:uv sync *", "uv sync --directory /tmp/x"),
        ("bash:uv sync *", "uv sync --project /tmp/x"),
        ("bash:pnpm test *", "pnpm test --dir /tmp/x"),
        ("bash:pnpm test *", "pnpm test -C /tmp/x"),
        ("bash:yarn test *", "yarn test --cwd /tmp/x"),
        ("bash:git grep *", "git grep -Ovim foo"),
        ("bash:git grep *", "git grep --open-files-in-pager=vim foo"),
        ("bash:git fetch *", "git fetch --upload-pack=x origin"),
        ("bash:git pull *", "git pull --upload-pack=x origin"),
        ("bash:git push *", "git push --receive-pack=x origin"),
        ("bash:cargo test *", "cargo test --config x"),
        (
            "bash:cargo build *",
            "cargo build --manifest-path=x/Cargo.toml",
        ),
        ("bash:go test *", "go test -exec x ./..."),
        ("bash:go build *", "go build -toolexec=x ./..."),
        ("bash:go vet *", "go vet -vettool=x ./..."),
        ("bash:npm test *", "npm test --script-shell=x"),
        ("bash:make test *", "make test CC=x"),
        ("bash:make test *", "make test -f x.mk"),
        ("bash:uv sync *", "uv sync --python=/tmp/x"),
        ("bash:docker *", "docker compose exec app ls"),
        ("bash:docker *", "docker container exec app ls"),
        ("bash:podman *", "podman unshare ls"),
        ("bash:oc *", "oc rsh pod ls"),
        ("bash:vagrant *", "vagrant winrm -c dir"),
        ("bash:pnpm *", "pnpm frobnicate"),
    ] {
        assert!(
            !allows_command(&[rule], command, RiskLevel::Safe),
            "{rule:?} must not lift {command:?}"
        );
    }
    // The same prefixes still cover their plain lines.
    for (rule, command) in [
        ("bash:git grep *", "git grep -n foo"),
        ("bash:cargo test *", "cargo test -p foo"),
        ("bash:go test *", "go test -run TestX ./..."),
        ("bash:npm test *", "npm test -- --watch"),
        ("bash:go build *", "go build -ldflags='-s -w' ./..."),
        ("bash:git commit *", "git commit -m 'fix: the parser'"),
        ("bash:make test *", "make test"),
        ("bash:docker *", "docker compose ps"),
    ] {
        assert!(
            allows_command(&[rule], command, RiskLevel::Safe),
            "{rule:?} must allow {command:?}"
        );
    }
    // An exact rule names the line itself.
    assert!(allows_command(
        &["bash:docker compose exec app ls"],
        "docker compose exec app ls",
        RiskLevel::Safe
    ));
}

/// The prefix-grant allowlist never offers a subcommand that the shared
/// runner table says hands a command over: the two cannot drift.
#[test]
fn the_prefix_allowlist_holds_no_runner() {
    for &(program, subcommand) in command::PREFIX_ALLOWLIST {
        assert!(
            !pled_harness_risk::runners::runs_handed_over_command(program, &[subcommand]),
            "{program} {subcommand} hands a command over"
        );
        let line = format!("{program} {subcommand}");
        assert!(!pled_harness_risk::invocations(&line).opaque, "{line:?}");
    }
}

fn project_with(files: &[&str]) -> (tempfile::TempDir, Project) {
    let temp = tempfile::tempdir().unwrap();
    for file in files {
        let path = temp.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    let project = Project::new(temp.path());
    (temp, project)
}

fn deny_in(texts: &[&str], command: &str, project: &Project) -> DenyVerdict {
    let subject = commands(command);
    let call = Call {
        tool: "bash",
        subject: Some(&subject),
        risk: Some(RiskLevel::Safe),
    };
    deny_verdict(&rules(texts), &call, project)
}

/// A rule program with `/` names a file: matched by path, never by the
/// literal text alone, and a bare name that PATH may resolve to it is unsure.
#[test]
fn a_deny_rule_with_a_program_path_matches_that_file() {
    let (temp, project) = project_with(&["deploy.sh", "other.sh", "scripts/deploy.sh"]);
    // As a model writes it into a bash command line: a `\` there is an escape, so on
    // Windows the drive path is spelled `C:/Users/...`.
    let slashed = |path: &std::path::Path| path.display().to_string().replace('\\', "/");
    let root = slashed(&project.real);
    let rule = ["bash:./deploy.sh *"];
    for command in [
        "./deploy.sh prod".to_string(),
        "./deploy.sh".to_string(),
        "./scripts/../deploy.sh".to_string(),
        format!("{root}/deploy.sh prod"),
        format!("{}/deploy.sh", slashed(temp.path())),
        "sh -c './deploy.sh'".to_string(),
        "ls && ./deploy.sh".to_string(),
    ] {
        assert!(
            matches!(deny_in(&rule, &command, &project), DenyVerdict::Denied(_)),
            "{command:?}"
        );
    }
    for command in [
        "deploy.sh",
        "scripts/deploy.sh",
        "cd scripts && ../deploy.sh",
    ] {
        assert!(
            !matches!(deny_in(&rule, command, &project), DenyVerdict::Clear),
            "{command:?} must not be clear"
        );
    }
    for command in ["./other.sh", "deploy", "echo ./deploy.sh"] {
        assert_eq!(
            deny_in(&rule, command, &project),
            DenyVerdict::Clear,
            "{command:?}"
        );
    }

    let absolute = ["bash:/usr/bin/curl *"];
    assert!(matches!(
        deny_in(&absolute, "/usr/bin/curl -s x", &project),
        DenyVerdict::Denied(_)
    ));
    assert!(matches!(
        deny_in(&absolute, "/usr/bin/../bin/curl x", &project),
        DenyVerdict::Denied(_)
    ));
    assert!(matches!(
        deny_in(&absolute, "curl -s x", &project),
        DenyVerdict::Unsure(_)
    ));
    assert_eq!(
        deny_in(&absolute, "/usr/bin/wget x", &project),
        DenyVerdict::Clear
    );

    // Without `/` the rule names the command, wherever it lives.
    let by_name = ["bash:curl *"];
    for command in ["curl x", "/usr/bin/curl x", "./curl x"] {
        assert!(
            matches!(deny_in(&by_name, command, &project), DenyVerdict::Denied(_)),
            "{command:?}"
        );
    }
}

/// A command monitor is a shell call for the rules: denied, allowed and
/// granted like `bash`; a monitor without a command runs none.
#[test]
fn a_monitor_command_is_judged_like_a_bash_call() {
    let project = Project::default();
    let subject = commands("git push");
    let watch = Call {
        tool: "monitor",
        subject: Some(&subject),
        risk: Some(RiskLevel::Low),
    };
    assert!(matches!(
        deny_verdict(&rules(&["bash:git push *"]), &watch, &project),
        DenyVerdict::Denied(_)
    ));
    assert!(matches!(
        deny_verdict(&rules(&["bash"]), &watch, &project),
        DenyVerdict::Denied(_)
    ));
    let file_watch = Call {
        tool: "monitor",
        subject: None,
        risk: Some(RiskLevel::Low),
    };
    assert_eq!(
        deny_verdict(&rules(&["bash:git push *"]), &file_watch, &project),
        DenyVerdict::Clear
    );
    assert!(matches!(
        deny_verdict(&rules(&["monitor"]), &file_watch, &project),
        DenyVerdict::Denied(_)
    ));

    let allow = rules(&["bash:cargo test *"]);
    let refs: Vec<&Rule> = allow.iter().collect();
    let tests = commands("cargo test -q");
    let call = Call {
        subject: Some(&tests),
        ..watch
    };
    assert!(allowed(&refs, &call, &project));
    let chained = commands("cargo test; rm -rf build");
    let call = Call {
        subject: Some(&chained),
        ..watch
    };
    assert!(!allowed(&refs, &call, &project));
    assert!(!allowed(&refs, &file_watch, &project));

    let clean = commands("cargo clean");
    let call = Call {
        subject: Some(&clean),
        ..watch
    };
    assert_eq!(suggest(&call).as_deref(), Some("bash:cargo clean *"));
    assert_eq!(
        suggest(&file_watch),
        None,
        "a bare `monitor` grant is never offered"
    );
    let stop = Call {
        tool: "monitor",
        subject: None,
        risk: Some(RiskLevel::Low),
    };
    assert_eq!(suggest(&stop), None);

    // A bare tool name never covers shell commands the call runs.
    let by_name = rules(&["monitor", "batch"]);
    let refs: Vec<&Rule> = by_name.iter().collect();
    let command_watch = Call {
        subject: Some(&tests),
        ..watch
    };
    assert!(!allowed(&refs, &command_watch, &project));
    assert!(allowed(&refs, &file_watch, &project));
    let ops = PermissionSubject::Commands(vec!["ls".into()]);
    let batch = Call {
        tool: "batch",
        subject: Some(&ops),
        risk: Some(RiskLevel::Low),
    };
    assert!(!allowed(&refs, &batch, &project));
    let reads = PermissionSubject::Commands(Vec::new());
    let batch = Call {
        subject: Some(&reads),
        ..batch
    };
    assert!(allowed(&refs, &batch, &project));
    // `bash` itself (every shell command) still covers a command monitor.
    let all = rules(&["bash"]);
    let refs: Vec<&Rule> = all.iter().collect();
    assert!(allowed(&refs, &command_watch, &project));
}
