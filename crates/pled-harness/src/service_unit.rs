//! `pled service`: the pure part — the systemd user unit's text, whether this machine
//! can run one, and what to say when it cannot. Nothing here touches the system, so the
//! decisions are tested without systemd.

use std::path::Path;

/// The unit's file name, in `~/.config/systemd/user/`.
pub const UNIT_NAME: &str = "pled.service";

/// What the installing shell passes on to the service: systemd's user manager does not
/// read the shell profile, so without these the daemon's tools (`cargo`, `node`, ...)
/// would not be found and a `PLED_HOME` of the shell would be ignored.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnitEnv<'a> {
    pub path: Option<&'a str>,
    pub pled_home: Option<&'a Path>,
}

/// A value inside systemd's double quotes: `\`, `"` and the `%` specifier are escaped.
fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '\n' => out.push_str("\\n"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// An `ExecStart=` word: quoted as above, with `$` doubled (systemd expands it there).
fn quote_exec(value: &str) -> String {
    quote(&value.replace('$', "$$"))
}

/// The path of the running binary as a service should start it: a binary replaced by an
/// update shows as `... (deleted)` through `/proc/self/exe`.
pub fn clean_exe(exe: &Path) -> String {
    let text = exe.to_string_lossy();
    text.strip_suffix(" (deleted)").unwrap_or(&text).to_owned()
}

/// The text of `pled.service`: the daemon in the foreground (systemd supervises it, so
/// no `--detach`), restarted when it fails.
pub fn unit_text(exe: &Path, env: UnitEnv<'_>) -> String {
    let mut text = String::from(
        "[Unit]\n\
         Description=Pled Harness daemon (pled serve)\n\
         \n\
         [Service]\n\
         Type=simple\n",
    );
    text.push_str(&format!(
        "ExecStart={} serve\n",
        quote_exec(&clean_exe(exe))
    ));
    text.push_str("Restart=on-failure\nRestartSec=2\n");
    if let Some(path) = env.path.filter(|path| !path.is_empty()) {
        text.push_str(&format!("Environment={}\n", quote(&format!("PATH={path}"))));
    }
    if let Some(home) = env.pled_home {
        text.push_str(&format!(
            "Environment={}\n",
            quote(&format!("PLED_HOME={}", home.display()))
        ));
    }
    text.push_str("\n[Install]\nWantedBy=default.target\n");
    text
}

/// What the host offers, as `pled service` probed it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// `/run/systemd/system` exists: systemd is this machine's init (not a container
    /// without it, not runit/OpenRC).
    pub booted: bool,
    /// `systemctl` runs.
    pub systemctl: bool,
    /// `systemctl --user` reaches a user manager (needs a login session or lingering).
    pub user_manager: bool,
    pub openrc: bool,
    pub runit: bool,
}

/// Why a systemd user service cannot be used here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// systemd is not the init system (a container, Alpine, Void, ...).
    NoSystemd { openrc: bool, runit: bool },
    /// systemd runs but there is no user manager to talk to (no login session).
    NoUserManager,
}

/// Whether `pled service` can use systemd on this machine.
pub fn classify(facts: Facts) -> Result<(), Unavailable> {
    if !facts.booted || !facts.systemctl {
        return Err(Unavailable::NoSystemd {
            openrc: facts.openrc,
            runit: facts.runit,
        });
    }
    if !facts.user_manager {
        return Err(Unavailable::NoUserManager);
    }
    Ok(())
}

/// What to tell the user instead of installing: the reason and the nearest alternative.
pub fn unavailable_text(reason: Unavailable, exe: &Path) -> String {
    let exe = clean_exe(exe);
    match reason {
        Unavailable::NoUserManager => {
            "systemd is running, but `systemctl --user` cannot reach your \
             user manager (no login session, or XDG_RUNTIME_DIR is unset).\n\
             Log in again (over ssh, not `su`/`sudo -u`), or as root run \
             `loginctl enable-linger <user>` once, and retry.\n"
                .to_owned()
        }
        Unavailable::NoSystemd { openrc, runit } => {
            let mut text = String::from(
                "systemd is not this machine's init system, so there is no user service to install.\n\
                 Simplest: start the daemon from your shell profile (~/.profile):\n\
                 \n    pled serve --detach\n\
                 \n(it exits when nothing needs it, unless remote control is on).\n",
            );
            if runit {
                text.push_str(&format!(
                    "\nrunit: /etc/sv/pled/run, then link it into the service directory:\n\
                     \n    #!/bin/sh\n    exec chpst -u USER {} serve\n",
                    quote_exec(&exe)
                ));
            }
            if openrc {
                text.push_str(&format!(
                    "\nOpenRC: /etc/init.d/pled, then `rc-update add pled`:\n\
                     \n    #!/sbin/openrc-run\n    command={}\n    command_args=\"serve\"\n    \
                     command_user=\"USER\"\n    command_background=true\n    pidfile=\"/run/pled.pid\"\n",
                    quote(&exe)
                ));
            }
            text
        }
    }
}

#[cfg(test)]
#[path = "service_unit_tests.rs"]
mod service_unit_tests;
