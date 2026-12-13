use super::*;

fn hands_over(line: &str) -> bool {
    let words: Vec<&str> = line.split_whitespace().collect();
    runs_handed_over_command(words[0], &words[1..])
}

#[test]
fn runners_hand_over_on_every_listed_trigger() {
    for line in [
        // always
        "npx x",
        "bunx x",
        "pnpx x",
        "uvx x",
        "sem x",
        "parallel x",
        "ssh host x",
        "mosh host",
        "sshpass -p x ssh host",
        "autossh host",
        "screen x",
        "tmux new",
        "nix-shell --run x",
        // subcommands, anywhere among the words
        "uv run x",
        "poetry run x",
        "pipenv run x",
        "pdm run x",
        "hatch run x",
        "rye run x",
        "conda run x",
        "mamba run x",
        "micromamba run x",
        "pixi exec x",
        "pipx run x",
        "bundle exec x",
        "bundle e x",
        "bundle ex x",
        "bundle exe x",
        "nix run x",
        "nix shell x",
        "nix develop x",
        "docker exec app x",
        "docker compose exec app x",
        "docker compose run app x",
        "docker container exec app x",
        "docker create img x",
        "podman exec app x",
        "podman unshare x",
        "podman machine ssh x",
        "nerdctl run img x",
        "kubectl exec pod x",
        "kubectl run img",
        "kubectl debug pod",
        "oc rsh pod x",
        "oc debug pod",
        "vagrant ssh -c x",
        "vagrant winrm -c x",
        "vagrant powershell -c x",
        "vagrant docker-exec app x",
        "lxc exec c x",
        "incus exec c x",
        // abbreviated package-manager subcommands
        "npm exec x",
        "npm exe x",
        "npm x x",
        "npm explore pkg",
        "npm --prefix . exec x",
        // unknown subcommands fall back to running a command or binary
        "pnpm git push",
        "pnpm frobnicate",
        "pnpm --filter app build",
        "pnpm exec x",
        "pnpm dlx x",
        "yarn eslint .",
        "yarn run build",
        "yarn workspace app build",
        "bun exec x",
        "bun x pkg",
        "bun run dev",
        "bun script.ts",
        // command-taking options, in any spelling the tool accepts
        "npm test --script-shell=x",
        "npm test --script-sh=x",
        "pnpm install --shell x",
        "cargo test --config x",
        "cargo build --manifest-path=x/Cargo.toml",
        "go test -exec x ./...",
        "go build --toolexec=x",
        "go vet -vettool=x",
        "make test CC=x",
        "make test -f x.mk",
        "make test --ev=x",
        "make -C dir test",
        "uv sync --python /tmp/x",
        "uv sync -p /tmp/x",
        "rg --pre x foo",
        // Fix round 6: options that name a linker, a package directory, a
        // config file or node options.
        "go build -ldflags=-extld=x .",
        "go test -ldflags -extar=x ./...",
        "go test -C dir ./...",
        "npm test --prefix dir",
        "npm test -C dir",
        "npm test --userconfig=x",
        "npm test --globalconfig x",
        "npm test --node-options=--require=x",
        "npm test --prefi dir",
        "uv sync --directory dir",
        "uv sync --project dir",
        "pnpm test --dir dir",
        "pnpm test -C dir",
        "yarn test --cwd dir",
        "yarn test --use-yarnrc x",
    ] {
        assert!(hands_over(line), "{line:?} must hand over a command");
    }
}

#[test]
fn plain_calls_of_runner_tools_hand_nothing_over() {
    for line in [
        "docker ps",
        "docker compose ps",
        "uv sync",
        "uv sync --package app",
        "npm install lodash",
        "npm install --save-dev x",
        "npm install --global x",
        "npm test -- --watch",
        "npm ci --no-audit",
        "pnpm install",
        "pnpm test",
        "pnpm run build",
        "yarn",
        "yarn install",
        "yarn add x",
        "yarn test",
        "bun install",
        "bun test",
        "cargo test -p foo",
        "cargo build --release",
        "go build -v ./...",
        "go build -ldflags=-s ./...",
        "go build -ldflags '-X main.v=1' ./...",
        "go test -run TestX ./...",
        "make test",
        "make -j4 test",
        "rg -p foo",
        "cargo",
    ] {
        assert!(!hands_over(line), "{line:?} hands nothing over");
    }
}

#[test]
fn git_is_answered_by_the_git_module() {
    for line in [
        "git submodule foreach x",
        "git bisect run make",
        "git rebase --exe x main",
        "git rebase -ix x main",
        "git difftool --ext x",
        "git difftool -yx x",
        "git difftool -t x",
        "git mergetool -t x",
        "git mergetool --tool=x",
        "git filter-branch --tree-filter x",
        "git filter-branch --tag-name-filter cat",
        "git grep -Ovim foo",
        "git grep --open-files-in-pager=x foo",
        "git fetch --upload-pack=x origin",
        "git clone -u x src dst",
        "git clone --template=/tmp/t src dst",
        "git pull --upload-pack x origin",
        "git ls-remote --upload-pack=x origin",
        "git push --receive-pack=x origin",
        "git send-email x.patch",
        "git instaweb",
        "git lfs pull",
        "git -c include.path=/tmp/x status",
        "git --config-env core.sshCommand=VAR fetch",
    ] {
        assert!(hands_over(line), "{line:?} must hand over a command");
    }
    for line in [
        "git status",
        "git grep foo",
        "git rebase main",
        "git mergetool",
        "git difftool HEAD",
        "git fetch origin",
        "git push origin main",
        "git -c user.name=x commit",
    ] {
        assert!(!hands_over(line), "{line:?} hands nothing over");
    }
}

#[test]
fn subcommand_candidates_fail_closed_on_option_values() {
    assert_eq!(subcommand_candidates(&NONE, &["install", "x"]), [0]);
    assert_eq!(
        subcommand_candidates(&NONE, &["--filter", "app", "build"]),
        [1, 2]
    );
    assert_eq!(subcommand_candidates(&NONE, &["--dir=x", "test"]), [1]);
    assert!(subcommand_candidates(&NONE, &["--version"]).is_empty());
    // A known value option's value is never the subcommand.
    let bun = RUNNERS.iter().find(|r| r.program == "bun").unwrap();
    assert!(subcommand_candidates(bun, &["-e", "x"]).is_empty());
    assert_eq!(subcommand_candidates(bun, &["-e", "x", "test"]), [2]);
}
