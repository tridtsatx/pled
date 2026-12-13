use pled_harness_types::{Effort, Mode};

use super::{step_effort, step_mode};
use crate::composer::WheelStep::{Next, Prev};

#[test]
fn effort_steps_along_the_models_ladder_and_stops_at_the_ends() {
    let ladder = [Effort::Low, Effort::High, Effort::Max];
    assert_eq!(step_effort(&ladder, Effort::Low, Next), Some(Effort::High));
    assert_eq!(step_effort(&ladder, Effort::High, Next), Some(Effort::Max));
    assert_eq!(step_effort(&ladder, Effort::Max, Next), None);
    assert_eq!(step_effort(&ladder, Effort::Low, Prev), None);
    assert_eq!(step_effort(&ladder, Effort::Max, Prev), Some(Effort::High));
}

#[test]
fn effort_off_the_ladder_steps_from_its_nearest_level() {
    let ladder = [Effort::Low, Effort::High];
    // Medium sits between: nearest lower is Low, so Next reaches High and Prev has nowhere to go.
    assert_eq!(
        step_effort(&ladder, Effort::Medium, Next),
        Some(Effort::High)
    );
    assert_eq!(step_effort(&ladder, Effort::Medium, Prev), None);
}

#[test]
fn a_model_without_levels_has_no_steps() {
    assert_eq!(step_effort(&[], Effort::Medium, Next), None);
}

#[test]
fn mode_steps_build_auto_plan_and_never_into_bypass() {
    assert_eq!(step_mode(Mode::Build, Next), Some(Mode::Auto));
    assert_eq!(step_mode(Mode::Auto, Next), Some(Mode::Plan));
    assert_eq!(step_mode(Mode::Plan, Next), None);
    assert_eq!(step_mode(Mode::Build, Prev), None);
    assert_eq!(step_mode(Mode::Plan, Prev), Some(Mode::Auto));
}

#[test]
fn the_wheel_can_leave_bypass_but_not_enter_or_pass_it() {
    assert_eq!(step_mode(Mode::Bypass, Prev), Some(Mode::Plan));
    assert_eq!(step_mode(Mode::Bypass, Next), None);
}
