//! The risk gate over commands handed to another program (Task 17): rated by
//! the inner command where the runner's grammar is modelled, at least
//! `Confirm` where it is not, and exec-capable `git config` writes asked.

use std::path::Path;

use crate::{RiskLevel, classify_with_home};

fn level(command: &str) -> RiskLevel {
    classify_with_home(
        command,
        Path::new("/home/tester/proj"),
        Path::new("/home/tester"),
    )
    .level
}

/// Every example of the task brief, with the command it hands over.
#[test]
fn the_brief_examples_are_rated_by_their_inner_command() {
    for (line, inner) in [
        ("ssh host rm -rf /", "rm -rf /"),
        ("docker exec c rm -rf /", "rm -rf /"),
        ("kubectl exec pod -- rm -rf /", "rm -rf /"),
        ("npm exec -- rm -rf /tmp/x", "rm -rf /tmp/x"),
        ("git submodule foreach 'rm -rf .'", "rm -rf ."),
        ("git rebase -x 'rm -rf ~' main", "rm -rf ~"),
    ] {
        assert_eq!(level(line), level(inner), "{line:?} rates as {inner:?}");
        assert!(level(line) > RiskLevel::Safe, "{line:?}");
    }
    assert_eq!(level("ssh host rm -rf /"), RiskLevel::Catastrophic);
    assert_eq!(
        level("git rebase -x 'rm -rf ~' main"),
        RiskLevel::Catastrophic
    );
}

#[test]
fn the_brief_examples_without_a_readable_command_are_at_least_confirm() {
    for line in [
        "git config core.hooksPath /tmp/h",
        "git config alias.x '!rm -rf ~'",
        "git config core.fsmonitor /tmp/fsmonitor.sh",
        "tmux new-session -d 'git push'",
        "printf 'git push\\0' | xargs -0 sh -c",
        "echo 'git push' | parallel",
        "parallel ::: 'git push'",
        "sem 'git push'",
        "sem --jobs 2 make",
    ] {
        assert!(
            level(line) >= RiskLevel::Confirm,
            "{line:?}: {:?}",
            level(line)
        );
    }
    // The alias body is a command line: its own rating counts too.
    assert_eq!(
        level("git config alias.x '!rm -rf ~'"),
        RiskLevel::Catastrophic
    );
}

#[test]
fn exec_capable_git_config_writes_are_confirm_or_higher() {
    for line in [
        "git config core.hooksPath .githooks",
        "git config core.fsmonitor ./watch",
        "git config core.sshCommand 'ssh -i key'",
        "git config core.pager less",
        "git config --global alias.up '!git fetch && git rebase'",
        "git config diff.img.textconv exiftool",
        "git config filter.lfs.clean 'git-lfs clean -- %f'",
        "git config filter.x.required true",
        "git config diff.external ./difftool.sh",
        "git config credential.helper store",
        "git config --local include.path ../shared.cfg",
        "git config --file .gitmodules submodule.lib.update '!make'",
        "git config set core.pager less",
        "git config --add core.hooksPath /tmp/h",
        "git config --type=path core.hooksPath /tmp/h",
        "git -C repo config core.hooksPath /tmp/h",
    ] {
        assert!(
            level(line) >= RiskLevel::Confirm,
            "{line:?}: {:?}",
            level(line)
        );
    }
    // A command value is rated as the command it is.
    assert_eq!(
        level("git config core.pager 'rm -rf ~'"),
        RiskLevel::Catastrophic
    );
    for line in [
        "git config user.name me",
        "git config alias.st status",
        "git config --get core.pager",
        "git config core.pager",
        "git config --unset core.hooksPath",
        "git config get core.pager",
        "git config --list",
    ] {
        assert_eq!(level(line), RiskLevel::Safe, "{line:?}");
    }
}

/// A modelled runner is rated by what it runs: harmless inner commands stay
/// Safe, destructive ones carry their own rating.
#[test]
fn a_modelled_runner_is_rated_by_its_inner_command() {
    for line in [
        "ssh host ls",
        "ssh -p 2222 -i key host uptime",
        "ssh host -t 'cd app && git pull'",
        "sshpass -p pw ssh host ls",
        "autossh -M 0 host ls",
        "ssh -N -L 8080:localhost:80 host",
        "docker exec -it app ls",
        "docker compose exec -T web python manage.py migrate",
        "podman exec -u root app id",
        "kubectl exec -it pod -c app -- ls /",
        "lxc exec c -- ls",
        "npx prettier --check .",
        "npx -y create-react-app web",
        "npm exec --package=eslint -- eslint .",
        "npm x eslint .",
        "pnpm dlx create-vite app",
        "pnpm exec jest",
        "pnpm build",
        "pnpm --filter app build",
        "yarn build",
        "yarn run lint",
        "yarn workspace app build",
        "bun run dev",
        "bun script.ts",
        "bunx tsc --noEmit",
        "uv run pytest -x",
        "uv run --with requests --python 3.12 python app.py",
        "uv tool run ruff check",
        "uvx ruff check",
        "poetry run pytest",
        "pipenv run pytest",
        "pdm run test",
        "hatch run test:cov",
        "rye run lint",
        "conda run -n env python x.py",
        "pixi run test",
        "pipx run black .",
        "bundle exec rspec",
        "bundle e rake",
        "nix develop -c cargo test",
        "nix shell nixpkgs#jq --command jq . x.json",
        "nix-shell -p jq --run 'jq . x.json'",
        "git bisect run make test",
        "git submodule foreach git pull",
        "git rebase --exec 'cargo test' main",
        "git push --receive-pack=git-receive-pack origin main",
        "make test CC=clang",
        "go test -exec /usr/local/bin/wasm-run ./...",
        "rg --pre pdftotext foo",
        "uv sync --python /usr/bin/python3.12",
    ] {
        assert_eq!(level(line), RiskLevel::Safe, "{line:?}");
    }
    for line in [
        "ssh host 'rm -rf ~'",
        "ssh -o ProxyCommand='rm -rf ~' host",
        "ssh -o 'LocalCommand rm -rf ~' host",
        "sshpass -p pw ssh host rm -rf /",
        "docker compose exec web rm -rf /",
        "kubectl exec pod -- sh -c 'rm -rf /'",
        "npx rm -rf ~",
        "npm exec -c 'rm -rf ~'",
        "pnpm exec rm -rf ~",
        "uv run rm -rf ~",
        "uvx --from x rm -rf ~",
        "poetry run rm -rf ~",
        "bundle exec rm -rf ~",
        "conda run -n env rm -rf ~",
        "nix develop -c rm -rf ~",
        "nix-shell --run 'rm -rf ~'",
        "git bisect run rm -rf ~",
        "git submodule foreach --recursive 'rm -rf ~'",
        "git filter-branch --tree-filter 'rm -rf ~' HEAD",
        "git rebase -ix 'rm -rf ~' main",
        "git rebase --exe='rm -rf ~' main",
        "git push --receive-pack='rm -rf ~' origin",
        "git fetch --upload-pack 'rm -rf ~' origin",
        "make CC='rm -rf ~'",
    ] {
        assert_eq!(level(line), RiskLevel::Catastrophic, "{line:?}");
    }
    // pnpm runs a subcommand it does not know as a binary.
    assert_eq!(level("pnpm git clean -fdx"), level("git clean -fdx"));
    assert_eq!(level("pnpm git clean -fdx"), RiskLevel::Low);
    // A program given arguments at run time runs on paths nobody saw.
    for line in [
        "go test -exec rm ./...",
        "rg --pre rm foo",
        "git difftool -x rm HEAD",
        "echo 'rm -rf ~/x' | ssh host sh",
        "cat deploy.sh | docker exec -i app bash",
    ] {
        assert!(
            level(line) >= RiskLevel::Confirm,
            "{line:?}: {:?}",
            level(line)
        );
    }
}

/// What a runner runs is not on the line, or its grammar is not modelled:
/// at least `Confirm`, and a destructive word still raises the rating.
#[test]
fn an_unreadable_handed_over_command_is_at_least_confirm() {
    for line in [
        "ssh host",
        "ssh -F ./cfg host ls",
        "ssh -I /tmp/p11.so host ls",
        "ssh -o Include=/tmp/cfg host ls",
        "ssh --bogus host ls",
        "mosh host",
        "screen -dm ls",
        "tmux ls",
        "docker run --rm alpine ls",
        "docker create alpine",
        "podman machine ssh",
        "kubectl run x --image=busybox",
        "kubectl exec pod ls",
        "oc rsh pod",
        "vagrant ssh -c ls",
        "npx --registry https://x pkg",
        "npm ex x",
        "npm explore lodash",
        "uv run --unknown-option x pytest",
        "nix run nixpkgs#hello",
        "nix develop",
        "nix-shell",
        "nix-shell -E 'with import <nixpkgs> {}; hello' --run hello",
        "yarn workspaces foreach run build",
        "cargo test --config 'target.x.runner=\"sh\"'",
        "make --eval='x:'",
        "make -E 'x:'",
        "make test FLAGS='$(shell id)'",
        "go build -ldflags='-extld=/tmp/cc' .",
        "go test -ldflags -extldflags=-B/tmp ./...",
        "npm test --node-options=--require=/tmp/x.js",
        "go test -exec",
        "git difftool -t meld",
        "git mergetool --tool=x",
        "git grep -Ovim foo",
        "git send-email x.patch",
        "git instaweb",
        "git lfs pull",
        "git clone --template=/tmp/t src dst",
        "git clone -c core.hooksPath=/tmp/h src dst",
        "git -c include.path=/tmp/x status",
        "git --config-env core.sshCommand=VAR fetch",
    ] {
        assert!(
            level(line) >= RiskLevel::Confirm,
            "{line:?}: {:?}",
            level(line)
        );
    }
    for line in [
        "tmux new-session -d 'rm -rf ~'",
        "screen -dm rm -rf ~",
        "docker run -v /:/host alpine rm -rf /",
        "parallel rm -rf ::: ~",
        "parallel ::: 'rm -rf ~'",
        "flock /tmp/lock -c 'rm -rf ~'",
        "vagrant ssh -c 'rm -rf ~'",
        "bun run --bun rm -rf ~",
    ] {
        assert_eq!(level(line), RiskLevel::Catastrophic, "{line:?}");
    }
}

/// Options that pick another project, config or recipe file make a line
/// opaque to permission rules but hand no command over: the gate rates the
/// line as usual.
#[test]
fn location_options_are_rated_as_usual() {
    for line in [
        "pnpm -C web install",
        "pnpm test --dir web",
        "npm test --prefix web",
        "npm ci --userconfig=./ci.npmrc",
        "yarn --cwd web install",
        "uv sync --directory backend",
        "uv sync --project backend",
        "make -C build",
        "make -f other.mk test",
        "go test -C sub ./...",
        "go build -overlay=o.json .",
        "cargo build --manifest-path sub/Cargo.toml",
    ] {
        assert!(crate::runners::runs_handed_over_command(
            line.split_whitespace().next().unwrap_or_default(),
            &line.split_whitespace().skip(1).collect::<Vec<_>>(),
        ));
        assert_eq!(level(line), RiskLevel::Safe, "{line:?}");
    }
}

/// A program name the shell computes is never read as a literal one, wherever
/// the expansion sits in the word.
#[test]
fn a_computed_program_is_confirm() {
    for line in ["${X:-/bin/rm} -rf /", "${U#/}rm -rf x", "$(echo rm) -rf x"] {
        assert!(
            level(line) >= RiskLevel::Confirm,
            "{line:?}: {:?}",
            level(line)
        );
    }
}
