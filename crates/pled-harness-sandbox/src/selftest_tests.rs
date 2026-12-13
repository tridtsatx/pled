use pled_harness_i18n::Localizer;

use super::*;
use crate::{linux, macos};

#[test]
fn probe_hints_follow_the_locale_without_translating_stderr() {
    let ru = Localizer::load("ru", &Default::default()).0;
    let en = Localizer::builtin();
    let stderr = "bwrap: Can't mount proc on /newroot/proc: Operation not permitted";
    let russian = |key: &str| ru.get(key, &[]).unwrap();
    let failure = SelfTestError::Failed(stderr.into());
    let reason = failure.explain("bwrap", linux::probe::hint, russian);
    assert!(
        reason.contains("/proc") && reason.contains("контейнер"),
        "{reason}"
    );
    assert!(reason.ends_with(&format!("({stderr})")));
    assert!(!reason.contains("pled runs inside"));
    assert!(
        failure
            .explain("bwrap", linux::probe::hint, |key| en.get(key, &[]).unwrap())
            .contains("nested /proc")
    );

    let denied = SelfTestError::Failed("bwrap: Permission denied".into());
    let reason = denied.explain("bwrap", linux::probe::hint, russian);
    assert!(reason.contains("пространств") && reason.ends_with("(bwrap: Permission denied)"));
    let empty = SelfTestError::Failed(String::new()).explain("bwrap", linux::probe::hint, russian);
    assert!(empty.contains("bubblewrap") && !empty.contains("()"));
    let seatbelt = SelfTestError::Failed("sandbox_apply: Operation not permitted".into());
    let reason = seatbelt.explain("sandbox-exec", macos::probe::hint, russian);
    assert!(
        reason.contains("вложенн") && reason.ends_with("(sandbox_apply: Operation not permitted)")
    );
}
