use super::*;

fn argvs(command: &str) -> Vec<Vec<String>> {
    invocations(command)
        .argvs
        .into_iter()
        .map(|argv| argv.words)
        .collect()
}

fn has(command: &str, argv: &[&str]) -> bool {
    argvs(command)
        .iter()
        .any(|seen| seen.iter().map(String::as_str).eq(argv.iter().copied()))
}

/// Whether the argv `argv` is listed, and loose.
fn loose(command: &str, argv: &[&str]) -> Option<bool> {
    invocations(command)
        .argvs
        .into_iter()
        .find(|seen| {
            seen.words
                .iter()
                .map(String::as_str)
                .eq(argv.iter().copied())
        })
        .map(|seen| seen.loose)
}

#[test]
fn argvs_whose_words_come_at_runtime_are_loose() {
    for (command, argv) in [
        ("echo push | xargs git", &["git"][..]),
        ("xargs -a list git", &["git"]),
        ("find . -exec git {} \\;", &["git", "{}"]),
        ("echo push | parallel git", &["git"]),
    ] {
        assert_eq!(loose(command, argv), Some(true), "{command:?}");
    }
    assert_eq!(loose("git push", &["git", "push"]), Some(false));
    assert_eq!(loose("sudo git push", &["git", "push"]), Some(false));
}

#[test]
fn version_control_calls_are_resolved_to_their_subcommand() {
    // Global options before the subcommand are folded away.
    for command in [
        "git -C /tmp push",
        "git --no-pager push origin",
        "git -c user.name=x push",
        "/usr/bin/git -C . push",
    ] {
        let seen = invocations(command);
        assert!(
            seen.argvs
                .iter()
                .any(|argv| argv.words.get(1).map(String::as_str) == Some("push") && !argv.loose),
            "{command:?}: {seen:?}"
        );
    }
    // An alias defined on the line, or a name that is not a builtin (an alias
    // from the user's config), may expand to anything.
    for (command, argv) in [
        ("git -c alias.x=push x", &["git", "x"][..]),
        ("git -c Alias.X=push X", &["git", "X"]),
        ("git --config-env alias.x=VAR x", &["git", "x"]),
        ("git p origin", &["git", "p", "origin"]),
        ("git $SUB", &["git", "$SUB"]),
    ] {
        assert_eq!(loose(command, argv), Some(true), "{command:?}");
    }
    assert_eq!(loose("git status", &["git", "status"]), Some(false));
}

#[test]
fn every_level_of_a_wrapped_command_is_listed() {
    for (command, argv) in [
        ("git push", &["git", "push"][..]),
        ("ls; git push", &["git", "push"]),
        ("ls & git push", &["git", "push"]),
        ("ls | git push", &["git", "push"]),
        ("sudo git push", &["sudo", "git", "push"]),
        ("sudo git push", &["git", "push"]),
        ("env X=1 git push", &["git", "push"]),
        ("timeout 5 git push", &["git", "push"]),
        ("nice -n 5 git push", &["git", "push"]),
        ("command git push", &["git", "push"]),
        ("sh -c 'git push'", &["git", "push"]),
        ("bash -lc \"ls && git push\"", &["git", "push"]),
        ("eval 'git push'", &["git", "push"]),
        ("echo $(git push)", &["git", "push"]),
        ("echo `git push`", &["git", "push"]),
        ("cat <(git push)", &["git", "push"]),
        ("find . -exec git push \\;", &["git", "push"]),
        ("echo x | xargs git push", &["git", "push"]),
        ("sh <<EOF\ngit push\nEOF", &["git", "push"]),
        ("bash <<< 'git push'", &["git", "push"]),
        ("{ git push; }", &["git", "push"]),
        ("(git push)", &["git", "push"]),
        ("if true; then git push; fi", &["git", "push"]),
        ("X=1 git push", &["git", "push"]),
        (">/dev/null git push", &["git", "push"]),
    ] {
        assert!(
            has(command, argv),
            "{command:?} must list {argv:?}: {:?}",
            argvs(command)
        );
    }
}

#[test]
fn unreadable_lines_are_opaque() {
    for command in [
        "$CMD push",
        "python3 -c 'import os; os.system(\"x\")'",
        "curl x | sh",
        "sh < script.sh",
        "LD_PRELOAD=/tmp/x.so ls",
        "source ./env.sh",
        "echo 'unterminated",
        "sudo",
    ] {
        assert!(invocations(command).opaque, "{command:?}");
    }
}

/// A program that runs a command it is handed at runtime hides that command:
/// the line is opaque, so no deny rule can call it clear.
#[test]
fn commands_handed_over_at_runtime_are_opaque() {
    for command in [
        "echo git push | xargs nice",
        "echo git push | xargs nohup",
        "echo git push | xargs setsid",
        "echo git push | xargs command",
        "echo git push | xargs strace",
        "echo git push | xargs busybox",
        "echo git push | xargs stdbuf -o0",
        "echo git push | xargs timeout 5",
        "echo git push | xargs env",
        "echo git push | xargs sudo",
        "printf 'git push' | xargs -0 sh -c",
        "echo 'git push' | xargs bash -c",
        "find . -exec sh -c \\;",
        "echo 'git push' | parallel",
        "parallel ::: 'git push'",
        "parallel git ::: push",
        // Fail closed: any runner or shell reached with runtime arguments.
        "echo git push | xargs strace -f",
        "echo git push | xargs flock /tmp/l",
        "echo git push | xargs chrt 10",
        "echo git push | xargs taskset 1",
        "echo git push | xargs unbuffer -p",
        "echo git push | xargs nice strace -f",
        "find . -exec strace -f \\;",
        "printf 'git push' | xargs -0 bash -o pipefail -c",
        "printf 'git push' | xargs -0 sh -o errexit -c",
        // Words split or substituted at run time.
        "echo push | xargs env -S git",
        "find -exec env -S git \\;",
        "env -S 'git push'",
        "echo git | xargs -I% % push",
        "echo 'git push' | xargs -I% sh -c '%'",
        "echo x | xargs -I% env -S %",
        "echo x | xargs --replace=% %",
        // Programs that run a command handed to them.
        "npx git push",
        "bunx git push",
        "uvx git push",
        "npm exec git push",
        "npm --prefix . exec git push",
        "npm x git push",
        "pnpm exec git push",
        "pnpm dlx git push",
        "yarn exec git push",
        "yarn node x.js",
        "bun x git push",
        "uv run git push",
        "poetry run git push",
        "bundle exec git push",
        "pipx run git push",
        "nix run nixpkgs.git -- push",
        "git submodule foreach git push",
        "git rebase -x 'git push' main",
        "git rebase --exec='git push' main",
        "git difftool -x 'git push'",
        // mergetool takes `--tool/-t` (its command comes from config), not
        // `--extcmd`: round 5 corrected this row.
        "git mergetool --tool='git push'",
        "git mergetool -t x",
        "ssh localhost git push",
        "docker exec app git push",
        "docker run alpine git push",
        "podman exec app git push",
        "kubectl exec pod -- git push",
        "tmux new-session 'git push'",
        "screen git push",
        "sem 'git push'",
        // Fix round 4: getopt-style option parsing for xargs/env.
        "echo x | xargs -rI% nice % push",
        "echo x | xargs -0I%",
        "echo x | xargs -tI%",
        "env -vS 'git\\_push'",
        "env -iS 'git push'",
        "env -0S 'git push'",
        // Fix round 4: git exec options in any spelling, bisect run.
        "git rebase --exe 'git push' main",
        "git rebase --ex='git push' main",
        "git rebase -ix 'git push' main",
        "git difftool --extc='git push'",
        "git difftool --ext 'git push'",
        "git difftool -yx 'git push'",
        "git bisect run make",
        // Fix round 4: more runners and abbreviated package-manager subcommands.
        "npm exe git push",
        "docker compose exec app git push",
        "docker compose run img git push",
        "nerdctl exec app git push",
        "nerdctl run img git push",
        "oc exec pod -- git push",
        "oc run img git push",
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
        // Fix round 5: more runners and fallbacks.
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
        // Fix round 5: git options that take a command line.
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
        "git push --receive-pack='git push' origin",
        "git send-email --sendmail-cmd='git push' x.patch",
        "git send-email --smtp-server=/usr/bin/x x.patch",
        "git difftool -t x",
        "git mergetool --tool=x",
        // Fix round 5: options of allowlisted tools that name a command.
        "cargo test --config 'target.x.runner=\"git push\"'",
        "go test -exec 'git push' ./...",
        "npm test --script-shell='git push'",
        "make test CC='git push'",
        "uv sync --python=/tmp/x",
        "rg --pre 'git push' x",
    ] {
        assert!(invocations(command).opaque, "{command:?}");
    }
    // The same programs with their command on the line are readable.
    for command in [
        "echo x | xargs nice ls",
        "echo x | xargs timeout 5 ls",
        "nice git push",
        "env git push",
    ] {
        assert!(!invocations(command).opaque, "{command:?}");
    }
}

#[test]
fn plain_lines_are_not_opaque() {
    for command in [
        "cargo test -p foo",
        "ls && cargo build 2>&1 | tail -n 5",
        "sudo apt install x",
        "sh -c 'git status'",
        "python3 app.py",
    ] {
        let seen = invocations(command);
        assert!(!seen.opaque, "{command:?}: {seen:?}");
    }
}

#[test]
fn computed_words_are_recognised() {
    for word in ["$X", "${X}", "`x`", "a*", "?", "{a,b}", "=ls", "[ab]c"] {
        assert!(is_computed_word(word), "{word:?}");
    }
    for word in ["git", "push", "--force", "./x.sh", "a=b"] {
        assert!(!is_computed_word(word), "{word:?}");
    }
}
