//! The Python and Ruby environment runners: `uv run`, `uvx`, `poetry run`,
//! `conda run`, `bundle exec` and their kin, `TOOL run [options] COMMAND …`.

use super::{Handed, after_options};
use crate::wrappers::{NO_OPTIONS, Spec};

/// `uv run` / `uv tool run` / `uvx`.
const UV_RUN: Spec = Spec {
    short_values: "pPCfi",
    short_flags: "qvnmsUh",
    long_values: &[
        "extra",
        "no-extra",
        "group",
        "no-group",
        "only-group",
        "with",
        "with-editable",
        "with-requirements",
        "from",
        "package",
        "env-file",
        "python",
        "python-platform",
        "index",
        "default-index",
        "index-url",
        "extra-index-url",
        "find-links",
        "index-strategy",
        "keyring-provider",
        "resolution",
        "prerelease",
        "fork-strategy",
        "exclude-newer",
        "no-build-package",
        "no-binary-package",
        "refresh-package",
        "reinstall-package",
        "upgrade-package",
        "link-mode",
        "config-setting",
        "cache-dir",
        "directory",
        "project",
        "config-file",
        "color",
        "python-preference",
        "allow-insecure-host",
    ],
    long_flags: &[
        "all-extras",
        "no-dev",
        "dev",
        "only-dev",
        "no-default-groups",
        "all-groups",
        "module",
        "script",
        "gui-script",
        "isolated",
        "active",
        "no-active",
        "no-sync",
        "locked",
        "frozen",
        "no-project",
        "no-editable",
        "exact",
        "inexact",
        "no-env-file",
        "all-packages",
        "offline",
        "no-cache",
        "quiet",
        "verbose",
        "native-tls",
        "no-progress",
        "no-config",
        "no-python-downloads",
        "refresh",
        "reinstall",
        "upgrade",
        "no-build",
        "no-binary",
        "no-build-isolation",
        "compile-bytecode",
        "no-sources",
        "managed-python",
        "no-managed-python",
        "preview",
        "help",
    ],
    ..NO_OPTIONS
};

pub(crate) fn uv(_: &str, _: &str, words: &[&str]) -> Vec<Handed> {
    after_options(&UV_RUN, 0, words)
}

/// `TOOL run [options] COMMAND …` of the Python / Ruby environment managers,
/// each with its own options (the common ones; any other is unreadable).
pub(crate) fn env_run(program: &str, _: &str, words: &[&str]) -> Vec<Handed> {
    let spec = match program {
        "poetry" => Spec {
            short_values: "CP",
            short_flags: "qvnhV",
            long_values: &["directory", "project"],
            long_flags: &[
                "quiet",
                "verbose",
                "no-interaction",
                "ansi",
                "no-ansi",
                "no-plugins",
                "no-cache",
                "help",
            ],
            ..NO_OPTIONS
        },
        "pdm" => Spec {
            short_values: "p",
            short_flags: "lsgvqh",
            long_values: &["project"],
            long_flags: &[
                "list",
                "site-packages",
                "global",
                "verbose",
                "quiet",
                "json",
                "recreate",
                "help",
            ],
            ..NO_OPTIONS
        },
        "rye" => Spec {
            short_flags: "lvqh",
            long_values: &["pyproject"],
            long_flags: &["list", "verbose", "quiet", "help"],
            ..NO_OPTIONS
        },
        "conda" | "mamba" | "micromamba" => Spec {
            short_values: "np",
            short_flags: "vqh",
            long_values: &["name", "prefix", "cwd"],
            long_flags: &[
                "live-stream",
                "no-capture-output",
                "verbose",
                "quiet",
                "debug",
                "dev",
                "help",
            ],
            ..NO_OPTIONS
        },
        "pixi" => Spec {
            short_values: "esc",
            short_flags: "vqh",
            long_values: &[
                "manifest-path",
                "environment",
                "spec",
                "channel",
                "platform",
            ],
            long_flags: &[
                "frozen",
                "locked",
                "clean-env",
                "force-activate",
                "force-reinstall",
                "verbose",
                "quiet",
                "help",
            ],
            ..NO_OPTIONS
        },
        "pipx" => Spec {
            short_values: "i",
            short_flags: "vqh",
            long_values: &["spec", "python", "index-url", "pip-args"],
            long_flags: &["no-cache", "path", "pypackages", "verbose", "quiet", "help"],
            ..NO_OPTIONS
        },
        "bundle" => Spec {
            short_flags: "h",
            long_values: &["gemfile"],
            long_flags: &["keep-file-descriptors", "verbose", "help"],
            ..NO_OPTIONS
        },
        // pipenv, hatch: no options of their own before the command.
        _ => NO_OPTIONS,
    };
    after_options(&spec, 0, words)
}
