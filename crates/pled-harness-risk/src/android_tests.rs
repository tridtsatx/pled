use std::path::Path;

use crate::{Platform, RiskAssessment, RiskLevel, classify_on};

fn assess(command: &str) -> RiskAssessment {
    classify_on(
        Platform::Unix,
        command,
        Path::new("/tmp/work"),
        Path::new("/data/data/com.termux/files/home"),
    )
}

fn level(command: &str) -> RiskLevel {
    assess(command).level
}

#[test]
fn package_manager_destructive_commands_require_confirmation() {
    for cmd in [
        "pm uninstall com.example.app",
        "pm uninstall -k --user 0 com.example.app",
        "pm clear com.example.app",
        "pm clear --user 0 com.example.app",
        "pm disable com.example.app",
        "pm disable-user com.example.app",
        "pm disable-user --user 0 com.example.app",
        "pm disable-until-used com.example.app",
        "pm --user 0 uninstall com.example.app",
        "cmd package uninstall com.example.app",
        "cmd package clear com.example.app",
        "cmd package disable com.example.app",
        "cmd package disable-user --user 0 com.example.app",
        "cmd package disable-until-used com.example.app",
        "cmd -w package uninstall com.example.app",
        "/system/bin/pm uninstall com.example.app",
        "/system/bin/cmd package clear com.example.app",
        r#""/system/bin/pm" 'uninstall' "com.example.app""#,
    ] {
        assert_eq!(level(cmd), RiskLevel::Confirm, "{cmd:?}");
    }
    let assessment = assess("pm uninstall --user 0 com.example.app");
    assert_eq!(
        assessment.findings[0].target.as_deref(),
        Some("com.example.app")
    );
}

#[test]
fn settings_mutations_require_confirmation() {
    for cmd in [
        "settings put global airplane_mode_on 1",
        "settings put secure enabled_accessibility_services com.example/.Svc",
        "settings put system screen_brightness 255",
        "settings delete global adb_enabled",
        "settings --user 0 put global stay_on_while_plugged_in 3",
        "cmd settings put global airplane_mode_on 1",
        "cmd settings delete secure ui_night_mode",
        "/system/bin/settings put system font_scale 1.2",
        r#"settings put global foo "bar baz""#,
    ] {
        assert_eq!(level(cmd), RiskLevel::Confirm, "{cmd:?}");
    }
    let assessment = assess("settings delete global adb_enabled");
    assert_eq!(
        assessment.findings[0].target.as_deref(),
        Some("global adb_enabled")
    );
}

#[test]
fn activity_manager_stops_and_kills_require_confirmation() {
    for cmd in [
        "am force-stop com.example.app",
        "am force-stop --user 0 com.example.app",
        "am kill com.example.app",
        "am kill-all",
        "cmd activity force-stop com.example.app",
        "cmd activity kill com.example.app",
        "cmd activity kill-all",
        "/system/bin/am force-stop com.example.app",
        "/system/bin/cmd activity kill-all",
    ] {
        assert_eq!(level(cmd), RiskLevel::Confirm, "{cmd:?}");
    }
    let assessment = assess("am force-stop --user 0 com.example.app");
    assert_eq!(
        assessment.findings[0].target.as_deref(),
        Some("com.example.app")
    );
}

#[test]
fn device_control_commands_require_confirmation() {
    for cmd in [
        "reboot",
        "reboot recovery",
        "reboot bootloader",
        "reboot -p",
        "/system/bin/reboot",
        "svc wifi disable",
        "svc wifi enable",
        "svc data disable",
        "svc power reboot",
        "svc power shutdown",
        "svc power stayon true",
        "svc bluetooth disable",
        "svc nfc disable",
        "svc usb setFunctions mtp",
        "svc wifi",
        "/system/bin/svc data enable",
        "wm size 1080x1920",
        "wm size reset",
        "wm size",
        "wm density 420",
        "wm overscan 0,0,0,0",
        "wm dismiss-keyguard",
        "/system/bin/wm density reset",
        "input tap 540 960",
        "input swipe 100 500 100 100 300",
        r#"input text "hello world""#,
        "input keyevent 26",
        "input touchscreen tap 100 200",
        "input -d 0 keyboard text abc",
        "/system/bin/input keyevent KEYCODE_HOME",
    ] {
        assert_eq!(level(cmd), RiskLevel::Confirm, "{cmd:?}");
    }
}

#[test]
fn storage_and_data_rm_mv_are_flagged_and_roots_are_catastrophic() {
    for cmd in [
        "rm -rf /sdcard",
        "rm -rf /sdcard/",
        "rm -rf /sdcard/.",
        "rm -rf /sdcard/Download/..",
        "rm -rf /sdcard/*",
        "rm -rf /storage/emulated",
        "rm -rf /storage/emulated/*",
        "rm -rf /storage/emulated/0",
        "rm -rf /storage/emulated/0/*",
        "rm -rf /storage/emulated/10",
        "rm -rf /data",
        "rm -rf /data/*",
        "mv /sdcard /tmp/bak",
        "mv /data /tmp/bak",
        "mv /storage/emulated/0 /tmp/bak",
    ] {
        assert_eq!(level(cmd), RiskLevel::Catastrophic, "{cmd:?}");
    }
    for cmd in [
        "rm /sdcard/Download/old.apk",
        "rm -rf /sdcard/DCIM/Camera",
        "rm -- /sdcard/file.txt",
        "rm -rf /storage/emulated/0/Download",
        "rm /data/local/tmp/agent.bin",
        "rm -rf /data/data/com.example.app/cache",
        "rm /sdcard/foo*",
        "mv /sdcard/a.jpg /tmp/b.jpg",
        "mv /tmp/payload.apk /sdcard/Download/payload.apk",
        "mv -t /sdcard/Download /tmp/a.txt",
        "mv --target-directory=/data/local/tmp /tmp/a.txt",
        "mv -t/sdcard/bak /tmp/a.txt",
        "mv /data/local/tmp/a /data/local/tmp/b",
        "mv -S .bak /tmp/a /sdcard/a",
        "/system/bin/rm /sdcard/temp.txt",
        "toybox rm -rf /sdcard/DCIM",
    ] {
        assert_eq!(level(cmd), RiskLevel::Confirm, "{cmd:?}");
    }
}

#[test]
fn rm_with_cwd_on_sdcard_flags_relative_targets() {
    let assessment = classify_on(
        Platform::Unix,
        "rm notes.txt",
        Path::new("/sdcard"),
        Path::new("/data/data/com.termux/files/home"),
    );
    assert_eq!(assessment.level, RiskLevel::Confirm);
    assert!(
        assessment
            .findings
            .iter()
            .any(|f| f.reason.contains("Android storage"))
    );
}

#[test]
fn sensitive_dumpsys_queries_are_flagged_and_benign_ones_stay_lower() {
    for cmd in [
        "dumpsys",
        "dumpsys -t 10",
        "dumpsys account",
        "dumpsys -t 10 account",
        "dumpsys wifi",
        "dumpsys wifiscanner",
        "dumpsys sms",
        "dumpsys isms",
        "dumpsys mms",
        "dumpsys telephony",
        "dumpsys telephony.registry",
        "dumpsys iphonesubinfo",
        "dumpsys phone",
        "dumpsys contacts",
        "dumpsys location",
        "dumpsys clipboard",
        "dumpsys notification",
        "dumpsys usagestats",
        "dumpsys security",
        "dumpsys lock_settings",
        "dumpsys trust",
        "dumpsys credential",
        "dumpsys autofill",
        "/system/bin/dumpsys account",
    ] {
        assert_eq!(level(cmd), RiskLevel::Confirm, "{cmd:?}");
    }

    assert_eq!(level("dumpsys activity"), RiskLevel::Low);
    assert_eq!(level("dumpsys activity top"), RiskLevel::Low);

    for cmd in [
        "dumpsys battery",
        "dumpsys meminfo",
        "dumpsys meminfo com.example.app",
        "dumpsys package com.example.app",
        "dumpsys -l",
        "dumpsys --help",
        "dumpsys --skip account battery",
    ] {
        assert_eq!(level(cmd), RiskLevel::Safe, "{cmd:?}");
    }
}

#[test]
fn chained_wrapped_and_nested_shell_commands_are_caught() {
    for cmd in [
        "getprop ro.build.version.release && pm uninstall com.example.app",
        "dumpsys battery; settings put global airplane_mode_on 1",
        "true || am force-stop com.example.app",
        r#"sh -c "pm clear com.example.app""#,
        r#"sh -c '/system/bin/settings delete secure ui_night_mode'"#,
        r#"su -c "reboot recovery""#,
        r#"sudo sh -c "input tap 10 20""#,
        "env FOO=1 /system/bin/svc wifi disable",
        "x=$(dumpsys account)",
        "toybox rm -rf /sdcard",
    ] {
        assert!(level(cmd) >= RiskLevel::Confirm, "{cmd:?}");
    }
    assert_eq!(level("toybox rm -rf /sdcard"), RiskLevel::Catastrophic);
}

#[test]
fn benign_android_commands_and_non_matching_prefixes_stay_safe_or_low() {
    for cmd in [
        "pm list packages",
        "pm path com.example.app",
        "cmd package list packages",
        "cmd -l",
        "settings get global adb_enabled",
        "settings list system",
        "cmd settings get system screen_brightness",
        "am get-current-user",
        "getprop",
        "getprop ro.product.model",
        "logcat -d",
        "dumpsys battery",
        "dumpsys meminfo",
        "ls /sdcard",
        "ls -la /storage/emulated/0",
        "svc help",
        "wm help",
        "input help",
        r#"echo "pm uninstall com.example.app""#,
        r#"grep "settings delete" /tmp/log.txt"#,
        r#"printf '%s\n' "rm -rf /data""#,
    ] {
        assert_eq!(level(cmd), RiskLevel::Safe, "{cmd:?}");
    }

    // Sibling paths sharing a string prefix must not trigger Android path rules.
    for cmd in [
        "rm -rf /sdcard2/cache",
        "rm -rf /database/tmp",
        "rm -rf /storage/emulated_backup/old",
    ] {
        assert_eq!(level(cmd), RiskLevel::Low, "{cmd:?}");
    }
}

#[test]
fn windows_platform_skips_android_rules() {
    let assessment = classify_on(
        Platform::Windows,
        "pm uninstall com.example.app",
        Path::new(r"C:\proj"),
        Path::new(r"C:\Users\tester"),
    );
    assert_eq!(assessment.level, RiskLevel::Safe);
}
