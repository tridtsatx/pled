use super::*;

#[test]
fn outcomes_map_to_the_phase_that_answers_them() {
    let link = PathBuf::from("/Users/a/.local/bin/pled");
    assert_eq!(
        phase_after(false, Outcome::Done(link.clone())),
        Phase::Installed
    );
    assert_eq!(
        phase_after(true, Outcome::Done(link.clone())),
        Phase::InstalledUser(link)
    );
    assert_eq!(phase_after(false, Outcome::Cancelled), Phase::Cancelled);
    assert_eq!(
        phase_after(true, Outcome::Failed("no".into())),
        Phase::Failed("no".into())
    );
}
