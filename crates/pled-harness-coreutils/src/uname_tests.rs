use crate::test_util::{ok, sh};

#[test]
fn windows_kernel_name_carries_the_nt_version() {
    assert_eq!(
        super::windows_sysname(10, 0, 19045),
        "MINGW64_NT-10.0-19045"
    );
}

#[test]
fn defaults_to_the_kernel_name() {
    let name = ok("uname", &["-s"], "");
    assert!(!name.trim().is_empty());
    assert_eq!(ok("uname", &[], ""), name);
    if cfg!(windows) {
        assert!(name.starts_with("MINGW64_NT-"), "{name}");
    }
    if cfg!(target_os = "linux") {
        assert_eq!(name, "Linux\n");
    }
}

#[test]
fn machine_is_the_architecture() {
    let machine = ok("uname", &["-m"], "");
    assert_eq!(
        machine.trim(),
        match std::env::consts::ARCH {
            "x86" => "i686",
            other => other,
        }
    );
    if cfg!(target_arch = "x86_64") {
        assert_eq!(machine, "x86_64\n");
    }
}

#[test]
fn fields_come_in_canonical_order() {
    let all = ok("uname", &["-a"], "");
    let words: Vec<&str> = all.split_whitespace().collect();
    assert_eq!(words[0], ok("uname", &["-s"], "").trim());
    assert_eq!(words[1], ok("uname", &["-n"], "").trim());
    assert!(all.trim_end().ends_with(ok("uname", &["-o"], "").trim()));
    assert_eq!(
        ok("uname", &["-mr"], ""),
        format!(
            "{} {}\n",
            ok("uname", &["-r"], "").trim(),
            ok("uname", &["-m"], "").trim()
        )
    );
    assert_eq!(ok("uname", &["-p", "-i"], ""), "unknown unknown\n");
}

#[test]
fn unknown_flags_and_operands_are_errors() {
    assert_eq!(sh("uname", &["-z"], None).1, 2);
    assert_eq!(sh("uname", &["extra"], None).1, 2);
}
