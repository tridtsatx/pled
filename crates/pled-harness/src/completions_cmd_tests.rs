use std::process::{Command, Stdio};

use clap::Parser;

use super::{ShellArg, build_completion_command, generate};
use crate::cli::{Cli, Command as CliCommand};

fn render(shell: ShellArg) -> String {
    let mut buf = Vec::new();
    generate(shell, &mut buf).expect("generate completion");
    String::from_utf8(buf).expect("completion script is valid UTF-8")
}

fn check_syntax(program: &str, args: &[&str], script: &str) {
    let exists = Command::new(program)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if exists.is_err() {
        return;
    }
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn shell syntax check");
    use std::io::Write;
    child
        .stdin
        .as_mut()
        .expect("piped stdin")
        .write_all(script.as_bytes())
        .expect("write script");
    let out = child.wait_with_output().expect("wait shell syntax check");
    assert!(
        out.status.success(),
        "{program} syntax check failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn parses_all_supported_shells_and_rejects_unknown() {
    for (raw, expected) in [
        ("sh", ShellArg::Sh),
        ("bash", ShellArg::Bash),
        ("zsh", ShellArg::Zsh),
        ("fish", ShellArg::Fish),
        ("powershell", ShellArg::Powershell),
        ("elvish", ShellArg::Elvish),
    ] {
        let cli = Cli::try_parse_from(["pled", "completions", raw]).expect("parse completions");
        assert!(
            matches!(cli.command, Some(CliCommand::Completions { shell }) if shell == expected),
            "expected {expected:?} for {raw}"
        );
    }
    assert!(Cli::try_parse_from(["pled", "completions", "tcsh"]).is_err());
}

fn collect_subcommand_names(cmd: &clap::Command, out: &mut Vec<String>) {
    for arg in cmd.get_arguments() {
        assert!(
            !arg.is_hide_set(),
            "completion command {} leaked hidden arg {}",
            cmd.get_name(),
            arg.get_id()
        );
    }
    for sub in cmd.get_subcommands() {
        assert!(
            !sub.is_hide_set(),
            "completion command {} leaked hidden subcommand {}",
            cmd.get_name(),
            sub.get_name()
        );
        out.push(sub.get_name().to_owned());
        collect_subcommand_names(sub, out);
    }
}

#[test]
fn scripts_cover_commands_enriched_values_and_hide_internals() {
    let visible = [
        "run",
        "serve",
        "sessions",
        "remote",
        "daemon",
        "completions",
        "bugreport",
        "feedback",
    ];
    let enriched = ["build", "auto", "plan", "bypass", "xhigh", "claude"];
    let hidden = [
        "shell-worker",
        "doc-worker",
        "mcp-bridge",
        "open-url",
        "calibrate",
        "measurements",
    ];

    let mut subcommands = Vec::new();
    collect_subcommand_names(&build_completion_command(), &mut subcommands);
    for internal in hidden {
        assert!(
            !subcommands.iter().any(|name| name == internal),
            "completion command tree leaked hidden command {internal}"
        );
    }

    for shell in [ShellArg::Bash, ShellArg::Zsh, ShellArg::Fish] {
        let script = render(shell);
        for cmd in visible {
            assert!(
                script.contains(cmd),
                "{shell:?} script missing subcommand {cmd}"
            );
        }
        for val in enriched {
            assert!(script.contains(val), "{shell:?} script missing value {val}");
        }
        for internal in hidden {
            let leaked = match shell {
                ShellArg::Bash => script.contains(internal),
                ShellArg::Zsh => {
                    script.contains(&format!("'{internal}:"))
                        || script
                            .contains(&format!("_pled__{}_commands", internal.replace('-', "_")))
                }
                ShellArg::Fish => {
                    script.contains(&format!("-a \"{internal}\""))
                        || script.contains(&format!("__fish_seen_subcommand_from {internal}"))
                }
                ShellArg::Sh | ShellArg::Powershell | ShellArg::Elvish => false,
            };
            assert!(
                !leaked,
                "{shell:?} script leaked hidden command entry {internal}"
            );
        }
        assert!(script.contains("pled"), "{shell:?} missing pled");
        assert!(
            script.contains("pled-harness"),
            "{shell:?} missing pled-harness"
        );
    }

    let sh_script = render(ShellArg::Sh);
    assert!(sh_script.contains("pled"));
    assert!(sh_script.contains("pled-harness"));
    assert!(sh_script.contains("ZSH_VERSION"));
    assert!(sh_script.contains("BASH_VERSION"));

    let zsh_script = render(ShellArg::Zsh);
    assert!(zsh_script.starts_with("#compdef pled pled-harness\n"));
    assert!(zsh_script.contains("if [ \"$funcstack[1]\" = \"_pled\" ]; then"));
    assert!(zsh_script.contains("compdef _pled pled pled-harness\n"));

    let fish_script = render(ShellArg::Fish);
    assert!(fish_script.contains("complete -c pled-harness -w pled\n"));
}

#[test]
fn generated_scripts_pass_available_shell_syntax_checks() {
    check_syntax("sh", &["-n"], &render(ShellArg::Sh));
    check_syntax("bash", &["-n"], &render(ShellArg::Bash));
    check_syntax("zsh", &["-n"], &render(ShellArg::Zsh));
    check_syntax("fish", &["-n"], &render(ShellArg::Fish));
}
