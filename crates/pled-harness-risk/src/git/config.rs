//! git config keys whose value git runs as a command, and `git config` calls
//! that write one.

/// Last components of config keys whose value git runs as a command line or
/// a program (`core.sshCommand`, `core.pager`, `credential.helper`,
/// `difftool.<tool>.cmd`, `mergetool.<tool>.path`, `merge.<driver>.driver`, …).
const RUNS_COMMAND: &[&str] = &[
    "pager",
    "editor",
    "external",
    "sshcommand",
    "fsmonitor",
    "textconv",
    "command",
    "program",
    "helper",
    "askpass",
    "hookspath",
    "clean",
    "smudge",
    "process",
    "packobjectshook",
    "cmd",
    "path",
    "driver",
    "gitproxy",
    "uploadpack",
    "receivepack",
    "sendmailcmd",
    "tocmd",
    "cccmd",
    "headercmd",
    "difffilter",
    "alternaterefscommand",
    "defaultkeycommand",
];

/// Whether git runs the value of config key `key` (lowercase) as a command.
pub(super) fn key_runs_command(key: &str) -> bool {
    let last = key.rsplit('.').next().unwrap_or(key);
    RUNS_COMMAND.contains(&last)
        || key.starts_with("pager.")
        || key.starts_with("alias.")
        || last == "update"
}

/// `-c` settings whose value git runs as a shell command line, and that
/// command line. An alias, and `submodule.<name>.update`, run only when the
/// value starts with `!`; elsewhere a leading `!` (a shell helper) is dropped.
pub(crate) fn command_in_config(setting: &str) -> Option<&str> {
    let (key, value) = setting.split_once('=')?;
    let key = key.to_ascii_lowercase();
    if key.starts_with("include.") || key.starts_with("includeif.") {
        return None;
    }
    let last = key.rsplit('.').next().unwrap_or(&key);
    if key.starts_with("alias.") || last == "update" {
        return value.strip_prefix('!');
    }
    key_runs_command(&key).then(|| value.strip_prefix('!').unwrap_or(value))
}

/// `git config` options whose value is the next word unless attached with `=`.
const VALUE_OPTIONS: &[&str] = &[
    "-f",
    "--file",
    "--blob",
    "--type",
    "--default",
    "--comment",
    "--value",
];

/// `git config` modes that write no value.
const READ_MODES: &[&str] = &[
    "--get",
    "--get-all",
    "--get-regexp",
    "--get-urlmatch",
    "--get-color",
    "--get-colorbool",
    "-l",
    "--list",
    "--unset",
    "--unset-all",
    "--rename-section",
    "--remove-section",
    "-e",
    "--edit",
];

/// The `(key, value)` settings a `git config` call (the words after
/// `config`) writes whose key makes git run a command later: `core.hooksPath`,
/// `core.fsmonitor`, `core.sshCommand`, `core.pager`, `credential.helper`,
/// `diff.external`, `*.textconv`, any `filter.*`, an `include.path`, an
/// `alias.*` or `submodule.*.update` value starting with `!`, and the rest of
/// the command keys git knows. Every adjacent pair of operands is tried, so an
/// option this reading does not know cannot shift the key out of sight.
pub(crate) fn config_writes<'a>(args: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    let mut operands = Vec::new();
    let mut index = 0;
    while let Some(&arg) = args.get(index) {
        index += 1;
        if arg == "--" {
            operands.extend_from_slice(&args[index..]);
            break;
        }
        if !arg.starts_with('-') || arg == "-" {
            operands.push(arg);
            continue;
        }
        let name = arg.split_once('=').map_or(arg, |(name, _)| name);
        if READ_MODES.contains(&name) {
            return Vec::new();
        }
        if VALUE_OPTIONS.contains(&name) && !arg.contains('=') {
            index += 1;
        }
    }
    let operands = match operands.split_first() {
        Some((&"set", rest)) => rest,
        Some((first, _))
            if matches!(
                *first,
                "get" | "list" | "unset" | "rename-section" | "remove-section" | "edit"
            ) =>
        {
            return Vec::new();
        }
        _ => &operands[..],
    };
    operands
        .windows(2)
        .filter(|pair| setting_runs_command(pair[0], pair[1]))
        .map(|pair| (pair[0], pair[1]))
        .collect()
}

/// Whether setting `key` to `value` makes git run a command later.
fn setting_runs_command(key: &str, value: &str) -> bool {
    let key = key.to_ascii_lowercase();
    let last = key.rsplit('.').next().unwrap_or(&key);
    if key.starts_with("alias.") || (key.starts_with("submodule.") && last == "update") {
        return value.starts_with('!');
    }
    key == "include.path"
        || (key.starts_with("includeif.") && last == "path")
        || key.starts_with("filter.")
        || key_runs_command(&key)
}
