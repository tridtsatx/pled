//! The Windows logon task against a recording fake: no test here reaches schtasks.

use std::cell::RefCell;
use std::path::PathBuf;

use super::*;

struct Fake {
    calls: RefCell<Vec<String>>,
    installed: bool,
    create_ok: bool,
    /// The task definition `schtasks /Create /XML` was given, as written on disk.
    xml: RefCell<Vec<u8>>,
}

impl Fake {
    fn new(installed: bool) -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            installed,
            create_ok: true,
            xml: RefCell::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

impl Runner for Fake {
    fn run(&self, program: &str, args: &[&str]) -> std::io::Result<Outcome> {
        assert_eq!(program, "schtasks");
        self.calls.borrow_mut().push(args.join(" "));
        let ok = match args {
            ["/Query", "/TN", TASK_NAME] => self.installed,
            ["/Create", "/TN", TASK_NAME, "/XML", file, "/F"] => {
                *self.xml.borrow_mut() = std::fs::read(file)?;
                self.create_ok
            }
            ["/Delete", "/TN", TASK_NAME, "/F"] => true,
            other => panic!("unexpected schtasks call {other:?}"),
        };
        Ok(Outcome {
            ok,
            stdout: String::new(),
            stderr: if ok {
                String::new()
            } else {
                "ERROR: Access is denied.".into()
            },
        })
    }
}

fn paths(dir: &Path) -> Paths {
    Paths::under(dir)
}

#[test]
fn task_xml_names_the_user_and_escapes_the_exe() {
    let xml = task_xml(Path::new(r"C:\Users\A & B\pled.exe"), r"DESKTOP\a<b");
    assert!(xml.contains(r"<Command>C:\Users\A &amp; B\pled.exe</Command>"));
    assert!(xml.contains("<Arguments>serve --detach</Arguments>"));
    assert_eq!(xml.matches(r"<UserId>DESKTOP\a&lt;b</UserId>").count(), 2);
    for setting in [
        "<LogonType>InteractiveToken</LogonType>",
        "<RunLevel>LeastPrivilege</RunLevel>",
        "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
        "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
        "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
        "<Priority>5</Priority>",
    ] {
        assert!(xml.contains(setting), "{setting}");
    }
}

#[test]
fn utf16_file_has_a_bom_and_little_endian_units() {
    assert_eq!(utf16_file("<a"), vec![0xff, 0xfe, b'<', 0, b'a', 0]);
}

#[test]
fn install_registers_the_task_from_xml_and_removes_the_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = paths(dir.path());
    let fake = Fake::new(false);
    let mut out = Vec::new();
    install(
        &fake,
        Path::new(r"C:\pled\pled.exe"),
        r"PC\me",
        &paths,
        &mut out,
    )
    .expect("install");
    let file: PathBuf = paths.runtime_dir.join("logon-task.xml");
    assert_eq!(
        fake.calls(),
        [format!(
            "/Create /TN {TASK_NAME} /XML {} /F",
            file.display()
        )]
    );
    assert_eq!(
        *fake.xml.borrow(),
        utf16_file(&task_xml(Path::new(r"C:\pled\pled.exe"), r"PC\me"))
    );
    assert!(!file.exists());
    let text = String::from_utf8(out).expect("utf8");
    assert!(text.contains(TASK_NAME), "{text}");
}

#[test]
fn install_failure_reports_schtasks_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut fake = Fake::new(false);
    fake.create_ok = false;
    let error = install(
        &fake,
        Path::new("pled.exe"),
        "me",
        &paths(dir.path()),
        &mut Vec::new(),
    )
    .expect_err("schtasks failed");
    assert!(
        format!("{error:#}").contains("Access is denied"),
        "{error:#}"
    );
    assert!(
        !paths(dir.path())
            .runtime_dir
            .join("logon-task.xml")
            .exists()
    );
}

#[test]
fn uninstall_deletes_an_installed_task_only() {
    let fake = Fake::new(true);
    uninstall(&fake, &mut Vec::new()).expect("uninstall");
    assert_eq!(
        fake.calls(),
        [
            format!("/Query /TN {TASK_NAME}"),
            format!("/Delete /TN {TASK_NAME} /F")
        ]
    );

    let fake = Fake::new(false);
    let mut out = Vec::new();
    uninstall(&fake, &mut out).expect("uninstall");
    assert_eq!(fake.calls(), [format!("/Query /TN {TASK_NAME}")]);
    assert!(!out.is_empty());
}

#[test]
fn status_reports_the_task_and_the_daemon() {
    let probe = Probe {
        daemon: Some((42, "1.2.3".into())),
        remote: None,
    };
    let mut out = Vec::new();
    status(&Fake::new(true), &probe, &mut out).expect("status");
    let text = String::from_utf8(out).expect("utf8");
    assert!(text.contains(TASK_NAME), "{text}");
    assert!(text.contains("42") && text.contains("1.2.3"), "{text}");

    let mut out = Vec::new();
    status(&Fake::new(false), &Probe::default(), &mut out).expect("status");
    let text = String::from_utf8(out).expect("utf8");
    assert!(!text.contains(TASK_NAME), "{text}");
}
