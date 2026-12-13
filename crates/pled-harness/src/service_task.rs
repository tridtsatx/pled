//! `pled service` on Windows: a logon task in the user's own Task Scheduler folder starts
//! the daemon when the user logs on. No Windows service and no admin rights: the task runs
//! with the user's limited token, only while they are logged on. Registered from an XML
//! definition because `schtasks /SC ONLOGON` cannot name the user (a trigger for any user
//! needs admin) and keeps the defaults that would stop the daemon (on battery, after 72 h)
//! or start it at below-normal priority.

use std::io::Write;
use std::path::Path;

use anyhow::{Context, bail};
use pled_harness_config::Paths;
use pled_harness_i18n::t;

use crate::cli::service_cmd::{Outcome, Probe, Runner, remote_line};

/// The task's name in the root folder of Task Scheduler.
pub const TASK_NAME: &str = "Pled Harness";

/// `COMPUTER\user` (or `DOMAIN\user`) of this process, the logon trigger's and the
/// principal's user. Not `%USERDOMAIN%`: an OpenSSH session sets it to `WORKGROUP`, which
/// Task Scheduler cannot resolve.
#[cfg(windows)]
pub fn current_user() -> anyhow::Result<String> {
    use windows_sys::Win32::Security::Authentication::Identity::{
        GetUserNameExW, NameSamCompatible,
    };
    // `DOMAIN\user`: at most 15 + 1 + 256 characters and the NUL.
    let mut buffer = [0u16; 280];
    let mut len = buffer.len() as u32;
    // SAFETY: a writable buffer of `len` UTF-16 units; on success `len` is the name's length
    // without the NUL.
    if unsafe { GetUserNameExW(NameSamCompatible, buffer.as_mut_ptr(), &mut len) } == 0 {
        return Err(std::io::Error::last_os_error()).context(t!("cli-service-task-no-user"));
    }
    Ok(String::from_utf16_lossy(&buffer[..len as usize]))
}

/// Text inside an XML element: `&`, `<`, `>` and quotes escaped.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// The task definition. The action is `serve --detach`: a daemon run by the task itself
/// would own the console Task Scheduler opens for it (a window for the whole session, and
/// the exec tasks' Ctrl-Break needs a daemon without a console). Priority 5 is normal: a
/// child of a below-normal process (the default 7) inherits that class.
pub fn task_xml(exe: &Path, user: &str) -> String {
    let exe = escape(&exe.to_string_lossy());
    let user = escape(user);
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Starts the Pled Harness daemon (pled serve) when you log on.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>serve --detach</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// `text` as `schtasks /XML` reads it without guessing: UTF-16LE with a byte-order mark.
pub fn utf16_file(text: &str) -> Vec<u8> {
    std::iter::once('\u{feff}')
        .chain(text.chars())
        .collect::<String>()
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn schtasks(runner: &dyn Runner, args: &[&str]) -> anyhow::Result<Outcome> {
    runner
        .run("schtasks", args)
        .with_context(|| t!("cli-service-task-run-failed", args = args.join(" ")))
}

fn schtasks_ok(runner: &dyn Runner, args: &[&str]) -> anyhow::Result<()> {
    let outcome = schtasks(runner, args)?;
    if outcome.ok {
        return Ok(());
    }
    let detail = if outcome.stderr.is_empty() {
        outcome.stdout
    } else {
        outcome.stderr
    };
    bail!(
        "{}",
        t!(
            "cli-service-task-failed",
            args = args.join(" "),
            detail = detail
        )
    )
}

fn installed(runner: &dyn Runner) -> anyhow::Result<bool> {
    Ok(schtasks(runner, &["/Query", "/TN", TASK_NAME])?.ok)
}

pub fn install(
    runner: &dyn Runner,
    exe: &Path,
    user: &str,
    paths: &Paths,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    let dir = &paths.runtime_dir;
    std::fs::create_dir_all(dir)
        .with_context(|| t!("cli-service-mkdir-failed", path = dir.display().to_string()))?;
    let file = dir.join("logon-task.xml");
    std::fs::write(&file, utf16_file(&task_xml(exe, user))).with_context(|| {
        t!(
            "cli-service-write-failed",
            path = file.display().to_string()
        )
    })?;
    let file_arg = file.to_string_lossy();
    let created = schtasks_ok(
        runner,
        &["/Create", "/TN", TASK_NAME, "/XML", &file_arg, "/F"],
    );
    // Only the registration needs the file; Task Scheduler keeps its own copy.
    let _ = std::fs::remove_file(&file);
    created?;
    writeln!(
        out,
        "{}\n{}\n{}\n{}\n{}",
        t!("cli-service-task-installed", task = TASK_NAME),
        t!("cli-service-task-start-hint"),
        t!(
            "cli-service-daemon-log",
            path = paths.daemon_log().display().to_string()
        ),
        t!("cli-service-check-hint"),
        t!("cli-service-idle-note")
    )?;
    Ok(())
}

/// Deletes the logon task when there is one (an uninstall of Pled); `false` when there was
/// none.
#[cfg(windows)]
pub fn remove_if_installed(runner: &dyn Runner) -> anyhow::Result<bool> {
    if !installed(runner)? {
        return Ok(false);
    }
    schtasks_ok(runner, &["/Delete", "/TN", TASK_NAME, "/F"])?;
    Ok(true)
}

pub fn uninstall(runner: &dyn Runner, out: &mut dyn Write) -> anyhow::Result<()> {
    if !installed(runner)? {
        writeln!(out, "{}", t!("cli-service-not-installed-uninstall"))?;
        return Ok(());
    }
    schtasks_ok(runner, &["/Delete", "/TN", TASK_NAME, "/F"])?;
    writeln!(
        out,
        "{}\n{}",
        t!("cli-service-task-removed", task = TASK_NAME),
        t!("cli-service-task-uninstalled-note")
    )?;
    Ok(())
}

pub fn status(runner: &dyn Runner, probe: &Probe, out: &mut dyn Write) -> anyhow::Result<()> {
    if installed(runner)? {
        writeln!(out, "{}", t!("cli-service-status-task", task = TASK_NAME))?;
    } else {
        writeln!(out, "{}", t!("cli-service-status-not-installed"))?;
    }
    match &probe.daemon {
        Some((pid, version)) => writeln!(
            out,
            "{}",
            t!(
                "cli-service-status-daemon-running",
                pid = pid.to_string(),
                version = version
            )
        )?,
        None => writeln!(out, "{}", t!("cli-service-status-daemon-stopped"))?,
    }
    writeln!(
        out,
        "{}",
        t!("cli-service-status-remote", detail = remote_line(probe))
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "service_task_tests.rs"]
mod service_task_tests;
