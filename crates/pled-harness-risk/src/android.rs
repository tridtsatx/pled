//! Android-specific command risk classification (Shizuku / Termux).
//!
//! Invoked by [`crate::assess`] for every parsed simple command on non-Windows
//! platforms, so pipelines, compound commands, wrappers (`sudo`, `env`, `su -c`,
//! `sh -c`, `toybox`, `busybox`), quoted arguments, and full paths such as
//! `/system/bin/pm` are already resolved before these rules run.

use std::path::Path;

use crate::paths;
use crate::tokenize::Token;
use crate::{RiskFinding, RiskLevel};

#[cfg(test)]
#[path = "android_tests.rs"]
mod android_tests;

/// Android `dumpsys` services whose output can expose credentials, PII,
/// location history, clipboard contents, notifications, or security state.
const SENSITIVE_DUMPSYS_SERVICES: &[&str] = &[
    "account",
    "autofill",
    "clipboard",
    "contacts",
    "country_detector",
    "credential",
    "iphonesubinfo",
    "isms",
    "location",
    "lock_settings",
    "mms",
    "notification",
    "phone",
    "security",
    "sms",
    "telephony",
    "telephony.registry",
    "trust",
    "usagestats",
    "wifi",
    "wifiscanner",
];

/// Control subcommands accepted by Android's `svc` tool.
const SVC_SERVICES: &[&str] = &[
    "bluetooth",
    "data",
    "nfc",
    "power",
    "system-server",
    "usb",
    "wifi",
];

/// Mutating or control subcommands accepted by Android's `wm` tool.
const WM_SUBCOMMANDS: &[&str] = &[
    "density",
    "disable-blur",
    "dismiss-keyguard",
    "fixed-to-user-rotation",
    "overscan",
    "reset",
    "scaling",
    "set-ignore-orientation-request",
    "set-user-rotation",
    "size",
];

/// Optional input-source prefixes accepted by Android's `input` command.
const INPUT_SOURCES: &[&str] = &[
    "any",
    "dpad",
    "gamepad",
    "joystick",
    "keyboard",
    "mouse",
    "rotaryencoder",
    "stylus",
    "touchpad",
    "touchnavigation",
    "touchscreen",
    "trackball",
];

/// Input injection subcommands accepted by Android's `input` command.
const INPUT_SUBCOMMANDS: &[&str] = &[
    "draganddrop",
    "keycombination",
    "keyevent",
    "motionevent",
    "press",
    "roll",
    "swipe",
    "tap",
    "text",
];

/// Classify one resolved simple command for Android-specific risks.
pub(crate) fn classify(name: &str, words: &[Token], cwd: &Path, home: &Path) -> Vec<RiskFinding> {
    let args: Vec<&str> = words.iter().skip(1).map(|t| t.text.as_str()).collect();
    match name {
        "pm" => classify_pm(&args, "pm"),
        "settings" => classify_settings(&args, "settings"),
        "am" => classify_am(&args, "am"),
        "cmd" => classify_cmd(&args),
        "reboot" => vec![confirm(
            "`reboot` reboots or powers off the Android device".to_string(),
            first_operand(&args, &[]).map(str::to_string),
        )],
        "svc" => classify_svc(&args),
        "wm" => classify_wm(&args),
        "input" => classify_input(&args),
        "dumpsys" => classify_dumpsys(&args),
        "rm" | "mv" => classify_storage_paths(name, &args, cwd, home),
        _ => Vec::new(),
    }
}

fn confirm(reason: String, target: Option<String>) -> RiskFinding {
    RiskFinding {
        level: RiskLevel::Confirm,
        reason,
        target,
    }
}

/// First non-flag positional token and its index in `args`, skipping values of `value_flags`.
fn first_subcommand<'a>(args: &'a [&'a str], value_flags: &[&str]) -> Option<(usize, &'a str)> {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        if *arg == "--" {
            return args.get(index + 1).copied().map(|cmd| (index + 1, cmd));
        }
        if value_flags.contains(arg) {
            index += 2;
            continue;
        }
        if arg.starts_with('-') && arg.len() > 1 {
            index += 1;
            continue;
        }
        return Some((index, *arg));
    }
    None
}

fn first_operand<'a>(args: &'a [&'a str], value_flags: &[&str]) -> Option<&'a str> {
    first_subcommand(args, value_flags).map(|(_, word)| word)
}

/// Remaining non-flag positional tokens after skipping `value_flags`.
fn operands<'a>(args: &'a [&'a str], value_flags: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut index = 0;
    let mut after_sep = false;
    while let Some(arg) = args.get(index) {
        index += 1;
        if !after_sep {
            if *arg == "--" {
                after_sep = true;
                continue;
            }
            if value_flags.contains(arg) {
                index += 1;
                continue;
            }
            if arg.starts_with('-') && arg.len() > 1 {
                continue;
            }
        }
        out.push(*arg);
    }
    out
}

fn classify_pm(args: &[&str], label: &str) -> Vec<RiskFinding> {
    let Some((index, subcmd)) = first_subcommand(args, &["--user"]) else {
        return Vec::new();
    };
    let description = match subcmd {
        "uninstall" => "removes an Android package",
        "clear" => "wipes all data and cache for an Android package",
        "disable" | "disable-user" | "disable-until-used" => {
            "disables an Android package or component"
        }
        _ => return Vec::new(),
    };
    let target = first_operand(&args[index + 1..], &["--user"]).map(str::to_string);
    vec![confirm(format!("`{label} {subcmd}` {description}"), target)]
}

fn classify_settings(args: &[&str], label: &str) -> Vec<RiskFinding> {
    let Some((index, subcmd)) = first_subcommand(args, &["--user"]) else {
        return Vec::new();
    };
    let description = match subcmd {
        "put" => "modifies an Android system setting",
        "delete" => "deletes an Android system setting",
        _ => return Vec::new(),
    };
    let rest = operands(&args[index + 1..], &["--user"]);
    let target = match rest.as_slice() {
        [namespace, key, ..] => Some(format!("{namespace} {key}")),
        [namespace] => Some((*namespace).to_string()),
        [] => None,
    };
    vec![confirm(format!("`{label} {subcmd}` {description}"), target)]
}

fn classify_am(args: &[&str], label: &str) -> Vec<RiskFinding> {
    let Some((index, subcmd)) = first_subcommand(args, &["--user"]) else {
        return Vec::new();
    };
    let description = match subcmd {
        "force-stop" => "force-stops an Android application",
        "kill" => "kills background processes for an Android application",
        "kill-all" => "kills all background Android processes",
        _ => return Vec::new(),
    };
    let target = if subcmd == "kill-all" {
        None
    } else {
        first_operand(&args[index + 1..], &["--user"]).map(str::to_string)
    };
    vec![confirm(format!("`{label} {subcmd}` {description}"), target)]
}

fn classify_cmd(args: &[&str]) -> Vec<RiskFinding> {
    let Some((index, service)) = first_subcommand(args, &[]) else {
        return Vec::new();
    };
    let rest = &args[index + 1..];
    match service {
        "package" => classify_pm(rest, "cmd package"),
        "settings" => classify_settings(rest, "cmd settings"),
        "activity" => classify_am(rest, "cmd activity"),
        _ => Vec::new(),
    }
}

fn classify_svc(args: &[&str]) -> Vec<RiskFinding> {
    let Some((index, service)) = first_subcommand(args, &[]) else {
        return Vec::new();
    };
    if !SVC_SERVICES.contains(&service) {
        return Vec::new();
    }
    let action = first_operand(&args[index + 1..], &[]);
    if matches!(action, Some("help")) {
        return Vec::new();
    }
    let target = match action {
        Some(act) => format!("{service} {act}"),
        None => service.to_string(),
    };
    vec![confirm(
        format!("`svc {service}` controls Android device hardware or system state"),
        Some(target),
    )]
}

fn classify_wm(args: &[&str]) -> Vec<RiskFinding> {
    let Some((index, subcmd)) = first_subcommand(args, &[]) else {
        return Vec::new();
    };
    if !WM_SUBCOMMANDS.contains(&subcmd) {
        return Vec::new();
    }
    let value = first_operand(&args[index + 1..], &[]);
    let target = match value {
        Some(val) => format!("{subcmd} {val}"),
        None => subcmd.to_string(),
    };
    vec![confirm(
        format!("`wm {subcmd}` modifies Android display or window manager state"),
        Some(target),
    )]
}

fn classify_input(args: &[&str]) -> Vec<RiskFinding> {
    let Some((index, word)) = first_subcommand(args, &["-d"]) else {
        return Vec::new();
    };
    let subcmd = if INPUT_SOURCES.contains(&word) {
        first_operand(&args[index + 1..], &["-d"])
    } else {
        Some(word)
    };
    let Some(subcmd) = subcmd else {
        return Vec::new();
    };
    if !INPUT_SUBCOMMANDS.contains(&subcmd) {
        return Vec::new();
    }
    vec![confirm(
        format!("`input {subcmd}` injects synthetic UI input into the Android device"),
        Some(subcmd.to_string()),
    )]
}

fn classify_dumpsys(args: &[&str]) -> Vec<RiskFinding> {
    let service = first_subcommand(args, &["-t", "--skip", "--priority"]).map(|(_, svc)| svc);
    let Some(service) = service else {
        if args
            .iter()
            .any(|arg| matches!(*arg, "-l" | "-h" | "--help"))
        {
            return Vec::new();
        }
        return vec![confirm(
            "`dumpsys` with no service dumps every Android system service, including \
             sensitive account, telephony, and notification data"
                .to_string(),
            None,
        )];
    };
    if SENSITIVE_DUMPSYS_SERVICES.contains(&service) {
        return vec![confirm(
            format!("`dumpsys {service}` reads sensitive Android device or user data into context"),
            Some(service.to_string()),
        )];
    }
    // `dumpsys activity` exposes active components and intent metadata, which
    // may carry deep-link parameters, while remaining useful for debugging.
    if service == "activity" {
        return vec![RiskFinding {
            level: RiskLevel::Low,
            reason: "`dumpsys activity` exposes running Android components and intent metadata"
                .to_string(),
            target: Some(service.to_string()),
        }];
    }
    Vec::new()
}

fn classify_storage_paths(name: &str, args: &[&str], cwd: &Path, home: &Path) -> Vec<RiskFinding> {
    let mut findings = Vec::new();
    for raw in storage_operands(name, args) {
        let expanded = paths::expand(raw, cwd, home);
        let wholesale_glob = raw.contains(['*', '?'])
            && expanded.file_name().is_some_and(|n| n == "*")
            && expanded.parent().is_some_and(is_android_root);
        if wholesale_glob {
            findings.push(RiskFinding {
                level: RiskLevel::Catastrophic,
                reason: format!(
                    "`{name}` would wipe the entire contents of a critical Android directory"
                ),
                target: Some(raw.to_string()),
            });
        } else if is_android_root(&expanded) {
            findings.push(RiskFinding {
                level: RiskLevel::Catastrophic,
                reason: format!(
                    "`{name}` targets a critical Android root directory that must never be \
                     destroyed"
                ),
                target: Some(expanded.display().to_string()),
            });
        } else if is_android_critical_path(&expanded) {
            findings.push(confirm(
                format!("`{name}` modifies or removes a path under Android storage or `/data`"),
                Some(expanded.display().to_string()),
            ));
        }
    }
    findings
}

fn storage_operands<'a>(name: &str, args: &'a [&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut after_sep = false;
    let mut skip_next = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if !after_sep {
            if *arg == "--" {
                after_sep = true;
                continue;
            }
            if name == "mv" {
                if matches!(*arg, "-S" | "--suffix") {
                    skip_next = true;
                    continue;
                }
                if matches!(*arg, "-t" | "--target-directory") {
                    continue;
                }
                if let Some(dir) = arg.strip_prefix("--target-directory=") {
                    out.push(dir);
                    continue;
                }
                if let Some(dir) = arg.strip_prefix("-t").filter(|d| !d.is_empty()) {
                    out.push(dir);
                    continue;
                }
            }
            if arg.starts_with('-') && arg.len() > 1 {
                continue;
            }
        }
        out.push(*arg);
    }
    out
}

fn is_android_root(path: &Path) -> bool {
    if path == Path::new("/sdcard")
        || path == Path::new("/storage/emulated")
        || path == Path::new("/data")
    {
        return true;
    }
    let mut parts = path.components().filter_map(|c| c.as_os_str().to_str());
    matches!(
        (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ),
        (Some("/"), Some("storage"), Some("emulated"), Some(user), None)
            if !user.is_empty() && user.bytes().all(|b| b.is_ascii_digit())
    )
}

fn is_android_critical_path(path: &Path) -> bool {
    path.starts_with("/sdcard")
        || path.starts_with("/storage/emulated")
        || path.starts_with("/data")
}
