use pled_harness_types::{Config, UpdatePhase, UpdateSource, UpdateStatus};

use crate::state::ClientState;

fn status(latest: &str, phase: UpdatePhase) -> Box<UpdateStatus> {
    Box::new(UpdateStatus {
        current: "1.1.0".into(),
        latest: Some(latest.into()),
        variant: "v3".into(),
        source: Default::default(),
        can_auto: true,
        checked_at: Some(1),
        phase,
    })
}

fn notices(state: &ClientState) -> usize {
    state.transcript.cells.len()
}

fn client() -> ClientState {
    ClientState::new(Config::default(), "t".into())
}

#[test]
fn terminal_uses_the_daemons_installer_or_owner() {
    let mut release = status("1.2.0", UpdatePhase::Idle);
    assert!(super::notice(&release).unwrap().contains("pled update"));
    release.can_auto = false;
    release.source = UpdateSource::PowerShell;
    let text = super::notice(&release).unwrap();
    assert!(
        text.contains("irm https://pled.sh/install.ps1 | iex"),
        "{text}"
    );
    assert!(!text.contains("curl"));
    release.source = UpdateSource::Managed("winget".into());
    let text = super::notice(&release).unwrap();
    assert!(
        text.contains("winget") && !text.contains("pled.sh"),
        "{text}"
    );
    release.phase = UpdatePhase::Installed {
        version: "1.2.0".into(),
    };
    assert!(super::notice(&release).unwrap().contains("restart"));
}

#[test]
fn a_terminal_announces_a_release_once() {
    let mut state = client();
    state.update_notices = true;
    state.apply_update_status(status("1.2.0", UpdatePhase::Idle));
    assert_eq!(notices(&state), 1);
    state.apply_update_status(status("1.2.0", UpdatePhase::Checking));
    state.apply_update_status(status("1.2.0", UpdatePhase::Idle));
    assert_eq!(
        notices(&state),
        1,
        "the same release is not announced twice"
    );
    state.apply_update_status(status("1.3.0", UpdatePhase::Idle));
    assert_eq!(notices(&state), 2);
    assert_eq!(
        state
            .update_status
            .as_deref()
            .and_then(|s| s.latest.as_deref()),
        Some("1.3.0")
    );
}

#[test]
fn the_gui_keeps_the_transcript_clean() {
    let mut state = client();
    state.apply_update_status(status("1.2.0", UpdatePhase::Idle));
    assert_eq!(notices(&state), 0);
    assert!(state.update_status.is_some());
}

#[test]
fn no_release_no_notice() {
    let mut state = client();
    state.update_notices = true;
    state.apply_update_status(status("1.1.0", UpdatePhase::Idle));
    assert_eq!(notices(&state), 0);
}
