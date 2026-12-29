//! Command-specific operand and flag parsers for [`super::write_target_paths`].

pub(super) fn short_bundle(arg: &str) -> Option<&str> {
    (arg.len() > 1 && arg.starts_with('-') && !arg.starts_with("--")).then(|| &arg[1..])
}

pub(super) fn has_long_option(args: &[&str], name: &str) -> bool {
    let eq = format!("--{name}=");
    let exact = format!("--{name}");
    args.iter()
        .take_while(|a| **a != "--")
        .any(|a| *a == exact || a.starts_with(&eq))
}

pub(super) fn operands<'a>(
    args: &[&'a str],
    short_values: &str,
    long_values: &[&str],
) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut index = 0;
    let mut options = true;
    while let Some(&arg) = args.get(index) {
        index += 1;
        if options && arg == "--" {
            options = false;
            continue;
        }
        if options && let Some(long) = arg.strip_prefix("--") {
            if !long.contains('=') && long_values.contains(&long) {
                index += 1;
            }
            continue;
        }
        if options && let Some(bundle) = short_bundle(arg) {
            if takes_next_short(bundle, short_values) {
                index += 1;
            }
            continue;
        }
        out.push(arg);
    }
    out
}

fn takes_next_short(bundle: &str, short_values: &str) -> bool {
    for (offset, ch) in bundle.char_indices() {
        if short_values.contains(ch) {
            return offset + ch.len_utf8() == bundle.len();
        }
    }
    false
}

fn extract_target_dir<'a>(args: &[&'a str]) -> Option<&'a str> {
    let mut index = 0;
    while let Some(&arg) = args.get(index) {
        index += 1;
        if arg == "--" {
            break;
        }
        if matches!(arg, "-t" | "--target-directory") {
            return args.get(index).copied();
        }
        if let Some(dir) = arg.strip_prefix("--target-directory=") {
            return Some(dir);
        }
        if let Some(bundle) = short_bundle(arg)
            && let Some(pos) = bundle.find('t')
        {
            let rest = &bundle[pos + 1..];
            return if rest.is_empty() {
                args.get(index).copied()
            } else {
                Some(rest)
            };
        }
    }
    None
}

pub(super) fn copy_destinations<'a>(args: &[&'a str], is_install: bool) -> Vec<&'a str> {
    if let Some(dir) = extract_target_dir(args) {
        return vec![dir];
    }
    let short_vals = if is_install { "gmoStZ" } else { "StZ" };
    let long_vals: &[&str] = if is_install {
        &[
            "group",
            "mode",
            "owner",
            "suffix",
            "target-directory",
            "context",
        ]
    } else {
        &["suffix", "target-directory", "context"]
    };
    let ops = operands(args, short_vals, long_vals);
    if is_install
        && args
            .iter()
            .take_while(|a| **a != "--")
            .any(|a| *a == "-d" || *a == "--directory")
    {
        return ops;
    }
    ops.last().copied().into_iter().collect()
}

pub(super) fn move_targets<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    if let Some(dir) = extract_target_dir(args) {
        out.push(dir);
    }
    out.extend(operands(
        args,
        "StZ",
        &["suffix", "target-directory", "context"],
    ));
    out
}

pub(super) fn link_destination<'a>(args: &[&'a str]) -> Vec<&'a str> {
    if let Some(dir) = extract_target_dir(args) {
        return vec![dir];
    }
    let ops = operands(args, "St", &["suffix", "target-directory"]);
    ops.last().copied().into_iter().collect()
}

pub(super) fn sed_in_place_files<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut in_place = false;
    let mut has_script = false;
    let mut files = Vec::new();
    let mut index = 0;
    let mut options = true;
    while let Some(&arg) = args.get(index) {
        index += 1;
        if options && arg == "--" {
            options = false;
            continue;
        }
        if options && arg.starts_with("--in-place") {
            in_place = true;
            if arg == "--in-place" && args.get(index) == Some(&"") {
                index += 1;
            }
            continue;
        }
        if options && (arg == "--expression" || arg == "--file") {
            has_script = true;
            index += 1;
            continue;
        }
        if options && (arg.starts_with("--expression=") || arg.starts_with("--file=")) {
            has_script = true;
            continue;
        }
        if options && arg == "--line-length" {
            index += 1;
            continue;
        }
        if options && arg.starts_with("--") {
            continue;
        }
        if options && let Some(bundle) = short_bundle(arg) {
            if bundle == "i" && args.get(index) == Some(&"") {
                in_place = true;
                index += 1;
                continue;
            }
            for (offset, ch) in bundle.char_indices() {
                if ch == 'i' {
                    in_place = true;
                    break;
                }
                if matches!(ch, 'e' | 'f') {
                    has_script = true;
                    if offset + ch.len_utf8() == bundle.len() {
                        index += 1;
                    }
                    break;
                }
                if ch == 'l' {
                    if offset + ch.len_utf8() == bundle.len() {
                        index += 1;
                    }
                    break;
                }
            }
            continue;
        }
        files.push(arg);
    }
    if !in_place {
        return Vec::new();
    }
    if !has_script && !files.is_empty() {
        files.remove(0);
    }
    files
}

pub(super) fn script_lang_in_place_files<'a>(program: &str, args: &[&'a str]) -> Vec<&'a str> {
    let takes_rest = if program == "ruby" {
        "eErIxCFKTWd"
    } else {
        "eEMmIxCdDF"
    };
    let in_place = args.iter().take_while(|a| **a != "--").any(|arg| {
        short_bundle(arg).is_some_and(|b| {
            b.chars()
                .take_while(|c| !takes_rest.contains(*c))
                .any(|c| c == 'i')
        })
    });
    if !in_place {
        return Vec::new();
    }
    operands(args, "eEIMm", &[])
}

pub(super) fn awk_in_place_files<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let in_place = args.iter().enumerate().any(|(i, arg)| {
        let next = args.get(i + 1).copied().unwrap_or_default();
        let named = |value: &str| value.starts_with("inplace");
        (matches!(*arg, "-i" | "--include") && named(next))
            || arg.strip_prefix("-i").is_some_and(named)
            || arg.strip_prefix("--include=").is_some_and(named)
    });
    if !in_place {
        return Vec::new();
    }
    let has_file_script = args.iter().take_while(|a| **a != "--").any(|a| {
        *a == "-f"
            || *a == "--file"
            || a.starts_with("--file=")
            || short_bundle(a).is_some_and(|b| b.ends_with('f'))
    });
    let mut files = operands(
        args,
        "fiv",
        &["include", "file", "field-separator", "assign"],
    );
    if !has_file_script && !files.is_empty() {
        files.remove(0);
    }
    files
}
