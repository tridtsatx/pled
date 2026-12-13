//! The service commands against a recording fake: no test here reaches the real systemctl.

use std::cell::RefCell;

use pled_harness_types::{RemoteDeviceInfo, RemoteLinkState, RemoteStatus};

use super::*;

struct Fake {
    calls: RefCell<Vec<String>>,
    systemctl: bool,
    user_manager: bool,
    active: &'static str,
    main_pid: &'static str,
    /// `loginctl show-user ... Linger`: `None` = the command fails.
    linger: Option<&'static str>,
    enable_linger_ok: bool,
}

impl Fake {
    fn new() -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            systemctl: true,
            user_manager: true,
            active: "inactive",
            main_pid: "0",
            linger: Some("no"),
            enable_linger_ok: true,
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }

    fn called(&self, call: &str) -> bool {
        self.calls.borrow().iter().any(|c| c == call)
    }
}

fn reply(ok: bool, stdout: &str) -> std::io::Result<Outcome> {
    Ok(Outcome {
        ok,
        stdout: stdout.to_owned(),
        stderr: String::new(),
    })
}

impl Runner for Fake {
    fn run(&self, program: &str, args: &[&str]) -> std::io::Result<Outcome> {
        let line = format!("{program} {}", args.join(" "));
        self.calls.borrow_mut().push(line.clone());
        match (program, args) {
            ("systemctl", _) if !self.systemctl => Err(std::io::ErrorKind::NotFound.into()),
            ("systemctl", ["--user", "show-environment"]) => reply(self.user_manager, ""),
            ("systemctl", ["--user", "is-active", _]) => {
                reply(self.active == "active", self.active)
            }
            ("systemctl", ["--user", "is-enabled", _]) => reply(true, "enabled"),
            ("systemctl", ["--user", "show", ..]) => reply(true, self.main_pid),
            ("systemctl", _) => reply(true, ""),
            ("loginctl", ["show-user", ..]) => match self.linger {
                Some(value) => reply(true, value),
                None => reply(false, ""),
            },
            ("loginctl", ["--no-ask-password", "enable-linger"]) => {
                reply(self.enable_linger_ok, "")
            }
            _ => panic!("unexpected command: {line}"),
        }
    }
}

fn host(dir: &Path) -> Host {
    Host {
        unit_dir: dir.join("systemd/user"),
        exe: PathBuf::from("/usr/bin/pled"),
        path_env: Some("/usr/bin".into()),
        pled_home: None,
        user: Some("dev".into()),
        booted: true,
        openrc: false,
        runit: false,
    }
}

fn run_install(host: &Host, fake: &Fake, probe: &Probe) -> (anyhow::Result<()>, String) {
    let paths = Paths::under(Path::new("/tmp/pled-service-test"));
    let mut out = Vec::new();
    let result = install(host, fake, probe, &paths, &mut out);
    (result, String::from_utf8(out).unwrap())
}

#[test]
fn install_writes_the_unit_reloads_and_starts_it() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path());
    let fake = Fake::new();
    let (result, out) = run_install(&host, &fake, &Probe::default());
    result.unwrap();

    let unit = std::fs::read_to_string(host.unit_dir.join(UNIT_NAME)).unwrap();
    assert!(unit.contains("ExecStart=\"/usr/bin/pled\" serve"), "{unit}");
    let calls = fake.calls();
    let at = |call: &str| {
        calls
            .iter()
            .position(|c| c == call)
            .unwrap_or_else(|| panic!("{call} in {calls:?}"))
    };
    assert!(
        at("systemctl --user daemon-reload") < at("systemctl --user enable --now pled.service")
    );
    assert!(!fake.called("systemctl --user restart pled.service"));
    assert!(fake.called("loginctl --no-ask-password enable-linger"));
    assert!(out.contains("Enabled and started"), "{out}");
    assert!(out.contains("Enabled lingering"), "{out}");
}

#[test]
fn install_asks_for_the_linger_command_when_it_needs_a_password() {
    let dir = tempfile::tempdir().unwrap();
    let mut fake = Fake::new();
    fake.enable_linger_ok = false;
    let (result, out) = run_install(&host(dir.path()), &fake, &Probe::default());
    result.unwrap();
    assert!(out.contains("loginctl enable-linger dev"), "{out}");
}

#[test]
fn install_leaves_lingering_alone_when_it_is_already_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut fake = Fake::new();
    fake.linger = Some("yes");
    let (result, _) = run_install(&host(dir.path()), &fake, &Probe::default());
    result.unwrap();
    assert!(!fake.called("loginctl --no-ask-password enable-linger"));
}

#[test]
fn install_restarts_a_running_service_only_when_the_unit_changed() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = host(dir.path());
    run_install(&host, &Fake::new(), &Probe::default())
        .0
        .unwrap();

    let mut running = Fake::new();
    running.active = "active";
    running.main_pid = "9";
    let probe = Probe {
        daemon: Some((9, "1.2.0".into())),
        remote: None,
    };
    run_install(&host, &running, &probe).0.unwrap();
    assert!(!running.called("systemctl --user restart pled.service"));

    host.exe = PathBuf::from("/opt/pled/pled");
    let mut running = Fake::new();
    running.active = "active";
    running.main_pid = "9";
    run_install(&host, &running, &probe).0.unwrap();
    assert!(running.called("systemctl --user restart pled.service"));
}

#[test]
fn install_does_not_fight_a_daemon_started_outside_the_service() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::new();
    let probe = Probe {
        daemon: Some((4242, "1.2.0".into())),
        remote: None,
    };
    let (result, out) = run_install(&host(dir.path()), &fake, &probe);
    result.unwrap();
    assert!(fake.called("systemctl --user enable pled.service"));
    assert!(
        !fake.calls().iter().any(|c| c.contains("--now")),
        "{:?}",
        fake.calls()
    );
    assert!(out.contains("pid 4242"), "{out}");
    assert!(
        out.contains("pled daemon stop && systemctl --user start pled.service"),
        "{out}"
    );
}

#[test]
fn install_starts_the_service_when_the_running_daemon_is_the_services_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut fake = Fake::new();
    fake.main_pid = "4242";
    let probe = Probe {
        daemon: Some((4242, "1.2.0".into())),
        remote: None,
    };
    run_install(&host(dir.path()), &fake, &probe).0.unwrap();
    assert!(fake.called("systemctl --user enable --now pled.service"));
}

#[test]
fn install_without_systemd_writes_nothing_and_says_what_to_do_instead() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = host(dir.path());
    host.booted = false;
    host.runit = true;
    let mut fake = Fake::new();
    fake.systemctl = false;
    let (result, out) = run_install(&host, &fake, &Probe::default());
    assert!(result.is_err());
    assert!(out.contains("pled serve --detach"), "{out}");
    assert!(out.contains("chpst"), "{out}");
    assert!(!host.unit_dir.exists());
    assert!(fake.calls().iter().all(|c| !c.contains("daemon-reload")));
}

#[test]
fn install_without_a_user_manager_asks_for_a_login_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut fake = Fake::new();
    fake.user_manager = false;
    let (result, out) = run_install(&host(dir.path()), &fake, &Probe::default());
    assert!(result.is_err());
    assert!(out.contains("user manager"), "{out}");
    assert!(!dir.path().join("systemd").exists());
}

#[test]
fn uninstall_stops_disables_and_removes_the_unit() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path());
    let fake = Fake::new();
    run_install(&host, &fake, &Probe::default()).0.unwrap();
    assert!(host.unit_dir.join(UNIT_NAME).exists());

    let fake = Fake::new();
    let mut out = Vec::new();
    uninstall(&host, &fake, &mut out).unwrap();
    assert!(!host.unit_dir.join(UNIT_NAME).exists());
    assert!(fake.called("systemctl --user disable --now pled.service"));
    assert!(fake.called("systemctl --user daemon-reload"));
    assert!(String::from_utf8(out).unwrap().contains("Removed"));
}

#[test]
fn uninstall_with_nothing_installed_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = host(dir.path());
    host.booted = false;
    let mut fake = Fake::new();
    fake.systemctl = false;
    let mut out = Vec::new();
    uninstall(&host, &fake, &mut out).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap().trim(),
        "No service installed."
    );
}

#[test]
fn status_reports_the_unit_the_daemon_and_remote_control() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path());
    run_install(&host, &Fake::new(), &Probe::default())
        .0
        .unwrap();

    let mut fake = Fake::new();
    fake.active = "active";
    fake.main_pid = "77";
    let probe = Probe {
        daemon: Some((77, "1.2.0".into())),
        remote: Some(RemoteStatus {
            enabled: true,
            link: RemoteLinkState::Connected,
            relay_url: "wss://relay.example".into(),
            devices: vec![RemoteDeviceInfo {
                id: "a".into(),
                name: "Pixel".into(),
                public_key: "k".into(),
                paired_at: 0,
                last_seen: None,
                connected: false,
            }],
            ..RemoteStatus::default()
        }),
    };
    let mut out = Vec::new();
    status(&host, &fake, &probe, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("pled.service active, enabled"), "{out}");
    assert!(
        out.contains("pid 77") && out.contains("run by the service"),
        "{out}"
    );
    assert!(out.contains("linger:  off"), "{out}");
    assert!(
        out.contains("on, connected; relay wss://relay.example; 1 device(s) paired"),
        "{out}"
    );
}

#[test]
fn status_tells_a_daemon_outside_the_service_and_remote_off() {
    let dir = tempfile::tempdir().unwrap();
    let probe = Probe {
        daemon: Some((5, "1.2.0".into())),
        remote: Some(RemoteStatus::default()),
    };
    let mut out = Vec::new();
    status(&host(dir.path()), &Fake::new(), &probe, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("not installed"), "{out}");
    assert!(out.contains("started outside the service"), "{out}");
    assert!(out.contains("remote:  off"), "{out}");
}
