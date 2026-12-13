use super::*;
use crate::testkit::{Fixture, config};
use crate::{NetworkPolicy, sandbox_status, wrap_command};

#[test]
fn a_working_runner_warns_without_claiming_commands_are_unconfined() {
    let fx = Fixture::new();
    let status = crate::probe_os_sandbox();
    assert!(status.is_available(), "{status:?}");
    let reason = status.reason().unwrap();
    assert!(
        reason.contains("Windows") && reason.contains("proxy"),
        "{reason}"
    );
    for mode in ["strict", "default", "off"] {
        let shown = sandbox_status(&fx.resolve(&config(mode)), Some(&status));
        assert_eq!(shown.warnings.iter().any(|w| w == reason), mode != "off");
        assert!(shown.degraded.is_none());
    }
}

#[test]
fn failed_resolution_never_launches_bare_even_in_default() {
    let fx = Fixture::new();
    for mode in ["default", "strict"] {
        let mut policy = fx.resolve(&config(mode)).policy;
        policy.writable_roots.clear();
        assert!(matches!(
            wrap_command(&policy, None, Command::new("unused")),
            Err(WrapError::Setup(_))
        ));
    }
}

#[test]
fn proxy_environment_overrides_the_host_only_when_requested() {
    let fx = Fixture::new();
    let mut policy = fx.resolve(&config("strict")).policy;
    let mut cmd = Command::new("unused");
    cmd.env("HTTP_PROXY", "host").env("NO_PROXY", "*");
    let get = |cmd: &Command, name: &str| {
        cmd.get_envs()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .and_then(|(_, v)| v.map(|s| s.to_owned()))
    };
    apply_env(&mut cmd, &policy, None).unwrap();
    assert_eq!(get(&cmd, "HTTP_PROXY").unwrap(), "http://127.0.0.1:9");
    assert_eq!(get(&cmd, "NO_PROXY").unwrap(), "");
    assert_eq!(get(&cmd, "CARGO_NET_OFFLINE").unwrap(), "true");
    assert_eq!(
        std::fs::canonicalize(get(&cmd, "TEMP").unwrap()).unwrap(),
        fx.tmp
    );
    policy.network = NetworkPolicy::Allowlist(vec!["example.org".into()]);
    assert!(matches!(
        wrap_command(&policy, None, Command::new("unused")),
        Err(WrapError::ProxyMissing)
    ));
    let mut cmd = Command::new("unused");
    apply_env(&mut cmd, &policy, Some(&NetBridge::loopback(49712))).unwrap();
    assert_eq!(get(&cmd, "HTTPS_PROXY").unwrap(), "http://127.0.0.1:49712");
    assert!(get(&cmd, "CARGO_NET_OFFLINE").is_none());
    policy.network = NetworkPolicy::Full;
    let mut cmd = Command::new("unused");
    cmd.env("HTTP_PROXY", "host");
    apply_env(&mut cmd, &policy, None).unwrap();
    assert_eq!(get(&cmd, "HTTP_PROXY").unwrap(), "host");
}

#[test]
fn bare_command_uses_the_child_path_and_cmd_keeps_the_canonical_cwd() {
    let fx = Fixture::new();
    let policy = fx.resolve(&config("strict")).policy;
    let cmd_exe = process::system_cmd().unwrap();
    let mut cmd = Command::new("cmd");
    cmd.env("Path", cmd_exe.parent().unwrap())
        .env("PATHEXT", ".EXE")
        .current_dir(&fx.proj)
        .args(["/d", "/c", "echo cwd>here"]);
    let job = test_job().unwrap();
    let child = prepare(&policy, cmd).unwrap().spawn(&job, false).unwrap();
    assert!(child.process.wait(10000).unwrap().success());
    assert_eq!(
        std::fs::read_to_string(fx.proj.join("here"))
            .unwrap()
            .trim(),
        "cwd"
    );
}

#[test]
fn both_modes_confine_the_actual_child_and_preserve_read_only_files() {
    for mode in ["default", "strict"] {
        let fx = Fixture::new();
        let mut policy = fx.resolve(&config(mode)).policy;
        let secret = fx.proj.join("secret");
        std::fs::write(&secret, "secret").unwrap();
        std::fs::write(fx.proj.join("locked"), "original").unwrap();
        policy.denied_read.push(secret);
        policy.denied_write.push(fx.proj.join("locked"));
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.current_dir(&fx.proj)
            .args([
                "--ignored",
                "--exact",
                "windows::windows_tests::child_checks",
                "--nocapture",
            ])
            .env("PLED_TEST_CHILD", &fx.proj)
            .env("PLED_QUOTE", "a=b");
        let WindowsCommand::Restricted(mut run) = wrap_command(&policy, None, cmd).unwrap() else {
            panic!("unconfined {mode}")
        };
        let name = &run.lease.token.desktop;
        run.command.env(
            "PLED_EXPECT_DESKTOP",
            String::from_utf16(&name[..name.len() - 1]).unwrap(),
        );
        let job = test_job().unwrap();
        let mut child = run.spawn(&job, false).unwrap();
        drop(child.stdin.take());
        let result = child.process.wait(15000).unwrap();
        let mut stderr = String::new();
        std::io::Read::read_to_string(&mut child.stderr, &mut stderr).unwrap();
        assert!(result.success(), "{result:?}: {stderr}");
        assert_eq!(std::fs::read(fx.proj.join("inside")).unwrap(), b"ok");
        assert_eq!(std::fs::read(fx.tmp.join("scratch")).unwrap(), b"ok");
        assert_eq!(std::fs::read(fx.proj.join("locked")).unwrap(), b"original");
        assert!(!fx.outside.join("escape").exists());
    }
}

#[test]
#[ignore = "role of both_modes_confine_the_actual_child_and_preserve_read_only_files"]
fn child_checks() {
    use windows_sys::Win32::System::StationsAndDesktops::{
        GetThreadDesktop, GetUserObjectInformationW, UOI_NAME,
    };
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    let mut name = [0u16; 128];
    let mut bytes = 0;
    unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId());
        assert_ne!(
            GetUserObjectInformationW(
                desktop,
                UOI_NAME,
                name.as_mut_ptr().cast(),
                size_of_val(&name) as u32,
                &mut bytes
            ),
            0
        );
    }
    assert_eq!(
        String::from_utf16(&name[..bytes as usize / 2 - 1]).unwrap(),
        std::env::var("PLED_EXPECT_DESKTOP").unwrap()
    );
    assert!(
        Command::new("where.exe")
            .arg("cmd.exe")
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(
        std::env::current_dir().unwrap().canonicalize().unwrap(),
        std::path::PathBuf::from(std::env::var_os("PLED_TEST_CHILD").unwrap())
    );
    assert_eq!(std::env::var("PLED_QUOTE").unwrap(), "a=b");
    assert_eq!(std::fs::read("locked").unwrap(), b"original");
    assert_eq!(
        std::fs::read("secret").unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(std::fs::write("locked", "changed").is_err());
    assert!(std::fs::remove_file("locked").is_err());
    assert!(std::fs::write("../outside/escape", "escape").is_err());
    std::fs::write(std::env::temp_dir().join("scratch"), "ok").unwrap();
    std::fs::write("inside", "ok").unwrap();
}
