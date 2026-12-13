use pled_harness_types::UpdateSource;

use super::install_hint;

#[test]
fn install_hint_uses_the_daemons_installer_or_owner() {
    let text = install_hint(&UpdateSource::PowerShell);
    assert!(
        text.contains("irm https://pled.sh/install.ps1 | iex"),
        "{text}"
    );
    assert!(!text.contains("curl"));
    let text = install_hint(&UpdateSource::Managed("winget".into()));
    assert!(
        text.contains("winget") && !text.contains("pled.sh"),
        "{text}"
    );
}
