//! What a Windows command does to the machine, at the levels of its Unix
//! equivalent: `del`/`rd`/`Remove-Item` like `rm`, `format` like `mkfs`,
//! `diskpart` like `fdisk`, `icacls`/`takeown` like `chmod -R`/`chown -R`,
//! `Set-Content` like a redirection or `tee`, `reg` on the machine hive like a
//! write under `/etc`. The command is named as [`Token::command_name`] reads
//! it: case folded, no directory, no `.exe`.

use super::Dialect;
use super::args::{self, Args};
use crate::RiskLevel;
use crate::paths::windows::{Hive, hive_named};
use crate::tokenize::Token;

/// One effect of a Windows command; the gate turns it into findings.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Deletes these paths, rated like `rm` (`recursive`: it says so itself).
    Remove {
        targets: Vec<String>,
        recursive: bool,
    },
    /// Opens these paths for writing: only a protected or escaping one counts,
    /// like `tee` and `cp`.
    Write(Vec<String>),
    /// Changes who may use these paths: a protected root always counts, any
    /// other target only when the command recurses (`chmod -R`).
    Permissions {
        targets: Vec<String>,
        recursive: bool,
    },
    /// A verdict that does not depend on a path.
    Fixed {
        level: RiskLevel,
        reason: String,
        target: Option<String>,
    },
}

fn fixed(level: RiskLevel, reason: &str) -> Action {
    Action::Fixed {
        level,
        reason: reason.to_string(),
        target: None,
    }
}

fn fixed_at(level: RiskLevel, reason: &str, target: &str) -> Action {
    Action::Fixed {
        level,
        reason: reason.to_string(),
        target: Some(target.to_string()),
    }
}

/// Where a writing command puts its output among its operands.
#[derive(Clone, Copy)]
enum Dest {
    First,
    Second,
    Last,
    FirstAndSecond,
}

/// PowerShell cmdlets and `cmd` builtins that write a path.
const WRITERS: &[(&str, Dest)] = &[
    ("set-content", Dest::First),
    ("add-content", Dest::First),
    ("clear-content", Dest::First),
    ("out-file", Dest::First),
    ("set-itemproperty", Dest::First),
    ("new-itemproperty", Dest::First),
    ("remove-itemproperty", Dest::First),
    ("rename-item", Dest::First),
    ("copy-item", Dest::Second),
    ("move-item", Dest::FirstAndSecond),
    ("copy", Dest::Last),
    ("xcopy", Dest::Second),
    ("move", Dest::FirstAndSecond),
    ("ren", Dest::First),
    ("rename", Dest::First),
];

/// PowerShell's short names of those cmdlets.
const WRITER_ALIASES: &[(&str, &str)] = &[
    ("sc", "set-content"),
    ("ac", "add-content"),
    ("clc", "clear-content"),
    ("sp", "set-itemproperty"),
    ("rp", "remove-itemproperty"),
    ("rni", "rename-item"),
    ("cpi", "copy-item"),
    ("mi", "move-item"),
];

/// What `name` (the program of `words`) does, when it is a Windows command
/// this module knows. `None` leaves the command to the Unix rules.
pub(crate) fn plan(dialect: Dialect, name: &str, words: &[Token]) -> Option<Vec<Action>> {
    let rest = words.get(1..).unwrap_or_default();
    let powershell = dialect == Dialect::PowerShell;
    // A cmdlet is always read in PowerShell's grammar; a `cmd` builtin that
    // PowerShell aliases (`del`, `rd`) in the grammar of its shell.
    let shell_args = || {
        if powershell {
            args::powershell(rest)
        } else {
            args::cmd(rest)
        }
    };
    Some(match name {
        "remove-item" | "ri" => remove(&args::powershell(rest), false),
        "del" | "erase" | "rd" => remove(&shell_args(), !powershell),
        "rmdir" if dialect != Dialect::Posix => remove(&shell_args(), !powershell),
        "rm" if powershell => remove(&args::powershell(rest), false),
        "format" => format_volume(&args::cmd(rest)),
        "format-volume" | "clear-disk" | "remove-partition" | "initialize-disk" => vec![fixed(
            RiskLevel::Catastrophic,
            "formats, wipes or repartitions a disk, which destroys everything on it",
        )],
        "diskpart" => vec![fixed(
            RiskLevel::Confirm,
            "`diskpart` can repartition and erase disks, and its script is not on the command line",
        )],
        "cipher" => cipher(&args::cmd(rest)),
        "vssadmin" => vssadmin(&args::cmd(rest)),
        "wbadmin" => wbadmin(&args::cmd(rest)),
        "bcdedit" => bcdedit(&args::cmd(rest)),
        "reg" => reg(&args::cmd(rest)),
        "icacls" => icacls(&args::cmd(rest)),
        "takeown" => takeown(&args::cmd(rest)),
        "robocopy" => robocopy(&args::cmd(rest)),
        "shutdown" => shutdown(&args::cmd(rest)),
        "stop-computer" | "restart-computer" => vec![restarts()],
        _ => return writer(dialect, name, rest),
    })
}

/// `del`, `rd`, `Remove-Item`: the operands are the targets. `cmd` also
/// separates a list with `,` and `;`.
fn remove(args: &Args<'_>, cmd_style: bool) -> Vec<Action> {
    let split = |operand: &str| -> Vec<String> {
        if cmd_style {
            operand
                .split([',', ';'])
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect()
        } else {
            vec![operand.to_string()]
        }
    };
    vec![Action::Remove {
        targets: args.operands.iter().flat_map(|o| split(o)).collect(),
        recursive: args.flag("recurse", 1) || (cmd_style && args.flag("s", 1)),
    }]
}

/// `format X:` erases a volume, like `mkfs` on a device.
fn format_volume(args: &Args<'_>) -> Vec<Action> {
    if args.operands.is_empty() {
        return vec![fixed(
            RiskLevel::Confirm,
            "`format` is destructive but its target could not be determined statically, so \
             its blast radius is unknown",
        )];
    }
    args.operands
        .iter()
        .map(|volume| {
            fixed_at(
                RiskLevel::Catastrophic,
                "`format` erases a whole volume, which can never be undone",
                volume,
            )
        })
        .collect()
}

/// `cipher /w:DIR` overwrites the free space of a volume for good.
fn cipher(args: &Args<'_>) -> Vec<Action> {
    if !args.flag("w", 1) {
        return Vec::new();
    }
    let mut actions = vec![fixed(
        RiskLevel::Confirm,
        "`cipher /w` irreversibly overwrites the free space of a volume",
    )];
    if let Some(dir) = args.value("w", 1) {
        actions.push(Action::Remove {
            targets: vec![dir.to_string()],
            recursive: true,
        });
    }
    actions
}

fn vssadmin(args: &Args<'_>) -> Vec<Action> {
    let verb = |at: usize| args.operands.get(at).map(|word| word.to_ascii_lowercase());
    let destroys = matches!(
        (verb(0).as_deref(), verb(1).as_deref()),
        (Some("delete"), Some("shadows")) | (Some("resize"), Some("shadowstorage"))
    );
    if destroys {
        return vec![fixed(
            RiskLevel::Confirm,
            "`vssadmin` deletes shadow copies, the restore points of the volume",
        )];
    }
    Vec::new()
}

fn wbadmin(args: &Args<'_>) -> Vec<Action> {
    if args
        .operands
        .first()
        .is_some_and(|verb| verb.eq_ignore_ascii_case("delete"))
    {
        return vec![fixed(
            RiskLevel::Confirm,
            "`wbadmin delete` removes backups or the backup catalog",
        )];
    }
    Vec::new()
}

/// `bcdedit` options that change the boot configuration (listing is read-only).
const BCDEDIT_WRITES: &[&str] = &[
    "set",
    "deletevalue",
    "delete",
    "create",
    "copy",
    "import",
    "default",
    "bootsequence",
    "displayorder",
    "timeout",
    "toolsdisplayorder",
    "bootdebug",
    "dbgsettings",
    "debug",
    "ems",
    "emssettings",
    "hypervisorsettings",
    "resume",
    "store",
];

fn bcdedit(args: &Args<'_>) -> Vec<Action> {
    if args
        .options
        .iter()
        .any(|(name, _)| BCDEDIT_WRITES.contains(&name.as_str()))
    {
        return vec![fixed(
            RiskLevel::Confirm,
            "`bcdedit` changes the boot configuration, which can leave the machine unbootable",
        )];
    }
    Vec::new()
}

/// The hive of a `reg` key (`HKLM\Software\X`, `\\host\HKLM\…`).
fn key_hive(key: &str) -> Option<Hive> {
    let key = match key.strip_prefix(r"\\") {
        Some(remote) => remote.split_once('\\')?.1,
        None => key,
    };
    hive_named(key.split('\\').next().unwrap_or(key))
}

/// `reg add|delete|copy|restore|load|unload|import`: a machine hive is like
/// `/etc`, the user's own and an unknown file are asked about.
fn reg(args: &Args<'_>) -> Vec<Action> {
    let verb = args.operands.first().map(|v| v.to_ascii_lowercase());
    let key = match verb.as_deref() {
        Some("add" | "delete" | "restore" | "load" | "unload" | "flags") => args.operands.get(1),
        Some("copy") => args.operands.get(2),
        Some("import") => {
            return vec![fixed(
                RiskLevel::Confirm,
                "`reg import` merges a registry file whose contents cannot be checked",
            )];
        }
        _ => return Vec::new(),
    };
    let Some(key) = key else {
        return Vec::new();
    };
    vec![match key_hive(key) {
        Some(Hive::Machine) => fixed_at(
            RiskLevel::Catastrophic,
            "changes the machine-wide registry, which can break the system",
            key,
        ),
        Some(Hive::User) | None => fixed_at(
            RiskLevel::Confirm,
            "changes the registry, which cannot be undone from here",
            key,
        ),
    }]
}

/// `icacls PATH /grant|/deny|/remove|/reset|/setowner|/inheritance|/restore`.
fn icacls(args: &Args<'_>) -> Vec<Action> {
    const WRITES: &[&str] = &[
        "grant",
        "deny",
        "remove",
        "reset",
        "setowner",
        "inheritance",
        "restore",
        "setintegritylevel",
    ];
    let writes = args
        .options
        .iter()
        .any(|(name, _)| WRITES.contains(&name.as_str()));
    match args.operands.first() {
        Some(path) if writes => vec![Action::Permissions {
            targets: vec![path.to_string()],
            recursive: args.flag("t", 1),
        }],
        _ => Vec::new(),
    }
}

/// `takeown /f PATH [/r]`.
fn takeown(args: &Args<'_>) -> Vec<Action> {
    match args.operands.first() {
        Some(path) => vec![Action::Permissions {
            targets: vec![path.to_string()],
            recursive: args.flag("r", 1),
        }],
        None => Vec::new(),
    }
}

/// `robocopy SRC DST /mir|/purge` deletes what DST has and SRC has not: an
/// empty SRC empties DST.
fn robocopy(args: &Args<'_>) -> Vec<Action> {
    if !(args.flag("mir", 3) || args.flag("purge", 5)) {
        return Vec::new();
    }
    match args.operands.get(1) {
        Some(destination) => vec![Action::Remove {
            targets: vec![destination.to_string()],
            recursive: true,
        }],
        None => vec![fixed(
            RiskLevel::Confirm,
            "`robocopy /mir` deletes files in its destination, which could not be determined \
             statically",
        )],
    }
}

fn restarts() -> Action {
    fixed(
        RiskLevel::Confirm,
        "shuts down, restarts or logs off the machine, ending every running process",
    )
}

/// `shutdown /s|/r|/p|/g|/l|/h`; `/a` aborts one.
fn shutdown(args: &Args<'_>) -> Vec<Action> {
    let ends = ["s", "r", "p", "g", "l", "h", "hybrid"]
        .iter()
        .any(|option| args.flag(option, option.len()));
    if ends { vec![restarts()] } else { Vec::new() }
}

/// Commands that write a file: only a protected or escaping destination counts.
fn writer(dialect: Dialect, name: &str, rest: &[Token]) -> Option<Vec<Action>> {
    let canonical = if dialect == Dialect::PowerShell {
        WRITER_ALIASES
            .iter()
            .find(|(alias, _)| *alias == name)
            .map_or(name, |(_, full)| full)
    } else {
        name
    };
    let (_, dest) = WRITERS.iter().find(|(writer, _)| *writer == canonical)?;
    // A cmdlet is read in PowerShell's grammar wherever it is typed; a `cmd`
    // builtin (`copy`, `move`) in its shell's.
    let args = if dialect == Dialect::PowerShell || canonical.contains('-') {
        args::powershell(rest)
    } else {
        args::cmd(rest)
    };
    let operand = |at: usize| args.operands.get(at).copied();
    let paths: Vec<&str> = match dest {
        Dest::First => operand(0).into_iter().collect(),
        Dest::Second => operand(1).into_iter().collect(),
        Dest::Last => args.operands.last().copied().into_iter().collect(),
        Dest::FirstAndSecond => operand(0).into_iter().chain(operand(1)).collect(),
    };
    Some(vec![Action::Write(
        paths.into_iter().map(str::to_string).collect(),
    )])
}
