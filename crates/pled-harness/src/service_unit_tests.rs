use std::path::Path;

use super::*;

#[test]
fn the_unit_runs_serve_in_the_foreground_and_restarts_on_failure() {
    let text = unit_text(Path::new("/home/me/.local/bin/pled"), UnitEnv::default());
    assert!(
        text.contains("ExecStart=\"/home/me/.local/bin/pled\" serve\n"),
        "{text}"
    );
    assert!(!text.contains("--detach"));
    assert!(text.contains("Restart=on-failure\nRestartSec=2\n"));
    assert!(text.contains("[Install]\nWantedBy=default.target\n"));
    assert!(
        !text.contains("Environment="),
        "no environment unless the shell has one"
    );
}

#[test]
fn the_shells_path_and_home_travel_into_the_unit_quoted() {
    let text = unit_text(
        Path::new("/opt/my pled/bin/pled"),
        UnitEnv {
            path: Some("/a:/b c:/100%"),
            pled_home: Some(Path::new("/srv/p\"x")),
        },
    );
    assert!(
        text.contains("ExecStart=\"/opt/my pled/bin/pled\" serve"),
        "{text}"
    );
    assert!(
        text.contains("Environment=\"PATH=/a:/b c:/100%%\"\n"),
        "{text}"
    );
    assert!(
        text.contains("Environment=\"PLED_HOME=/srv/p\\\"x\"\n"),
        "{text}"
    );
}

#[test]
fn a_dollar_in_the_binary_path_is_not_expanded_by_systemd() {
    let text = unit_text(Path::new("/x/$HOME/pled"), UnitEnv::default());
    assert!(
        text.contains("ExecStart=\"/x/$$HOME/pled\" serve"),
        "{text}"
    );
}

#[test]
fn an_updated_binary_is_started_by_its_real_path() {
    assert_eq!(
        clean_exe(Path::new("/usr/bin/pled (deleted)")),
        "/usr/bin/pled"
    );
    assert_eq!(clean_exe(Path::new("/usr/bin/pled")), "/usr/bin/pled");
}

#[test]
fn systemd_is_used_only_with_a_booted_systemd_and_a_user_manager() {
    let all = Facts {
        booted: true,
        systemctl: true,
        user_manager: true,
        openrc: false,
        runit: false,
    };
    assert_eq!(classify(all), Ok(()));
    assert_eq!(
        classify(Facts {
            booted: false,
            ..all
        }),
        Err(Unavailable::NoSystemd {
            openrc: false,
            runit: false
        })
    );
    assert_eq!(
        classify(Facts {
            systemctl: false,
            runit: true,
            ..all
        }),
        Err(Unavailable::NoSystemd {
            openrc: false,
            runit: true
        })
    );
    assert_eq!(
        classify(Facts {
            user_manager: false,
            ..all
        }),
        Err(Unavailable::NoUserManager)
    );
}

#[test]
fn without_systemd_the_message_has_a_one_line_alternative_and_the_init_snippet() {
    let exe = Path::new("/usr/local/bin/pled");
    let plain = unavailable_text(
        Unavailable::NoSystemd {
            openrc: false,
            runit: false,
        },
        exe,
    );
    assert!(plain.contains("pled serve --detach"));
    assert!(!plain.contains("runit") && !plain.contains("OpenRC"));
    let runit = unavailable_text(
        Unavailable::NoSystemd {
            openrc: false,
            runit: true,
        },
        exe,
    );
    assert!(
        runit.contains("chpst") && runit.contains("\"/usr/local/bin/pled\" serve"),
        "{runit}"
    );
    let openrc = unavailable_text(
        Unavailable::NoSystemd {
            openrc: true,
            runit: false,
        },
        exe,
    );
    assert!(
        openrc.contains("openrc-run") && openrc.contains("command=\"/usr/local/bin/pled\""),
        "{openrc}"
    );
    let no_manager = unavailable_text(Unavailable::NoUserManager, exe);
    assert!(no_manager.contains("enable-linger"));
}
