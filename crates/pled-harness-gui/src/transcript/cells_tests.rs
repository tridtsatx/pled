use super::{can_branch_assistant, can_branch_user, single_line_label};

#[test]
fn single_line_label_collapses_multiline_and_trims_blanks() {
    assert_eq!(single_line_label("cargo test"), "cargo test");
    assert_eq!(single_line_label("  set -e\ncargo test"), "set -e …");
    assert_eq!(single_line_label("\n\n  only\r\n\n"), "only");
    assert_eq!(single_line_label("first\r\nsecond\r\nthird"), "first …");
    assert_eq!(single_line_label("   \n\t  "), "");
    assert_eq!(single_line_label(""), "");
}

#[test]
fn branch_eligibility_requires_persisted_ids_and_completed_assistant_cells() {
    let persisted = (1u64 << 48) + 2 * (2 * (1 << 16)) + (1 << 16);
    let gap_slot = (1u64 << 48) + 2 * (2 * (1 << 16));
    let client_id = (1u64 << 63) | 9;

    assert!(can_branch_user(persisted));
    assert!(!can_branch_user(gap_slot));
    assert!(!can_branch_user(client_id));
    assert!(!can_branch_user(42));

    assert!(can_branch_assistant(persisted, true));
    assert!(!can_branch_assistant(persisted, false));
    assert!(!can_branch_assistant(gap_slot, true));
    assert!(!can_branch_assistant(client_id, true));
}

#[gpui::test]
fn user_cell_branch_controls_wrap_inside_narrow_bubble(cx: &mut gpui::TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::prelude::*;
    use gpui::{Bounds, Context, Pixels, Window, canvas, div, px};

    use crate::theme::{ActiveTheme as _, Theme, ThemeMode};

    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));

    struct NarrowUserHost {
        container: Rc<RefCell<Bounds<Pixels>>>,
        second_btn: Rc<RefCell<Bounds<Pixels>>>,
    }

    impl Render for NarrowUserHost {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = cx.theme().clone();
            let c_slot = self.container.clone();
            let b_slot = self.second_btn.clone();
            let branch_controls = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .min_w_0()
                .gap(theme.spacing.s4)
                .child(super::render_branch_button(
                    ("test-branch-here", 1),
                    "Branch from here",
                    |_, _| {},
                    cx,
                ))
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .child(
                            canvas(
                                move |bounds, _, _| *b_slot.borrow_mut() = bounds,
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                        .child(super::render_branch_button(
                            ("test-branch-edit", 1),
                            "Branch before & edit",
                            |_, _| {},
                            cx,
                        )),
                )
                .into_any_element();

            let cell = super::render_user_cell(
                1,
                3,
                "чето умирает постоянно",
                None,
                1_000,
                None,
                None,
                Some(branch_controls),
                36_000,
                cx,
            );

            div()
                .relative()
                .w(px(260.0))
                .flex()
                .flex_col()
                .child(
                    canvas(
                        move |bounds, _, _| *c_slot.borrow_mut() = bounds,
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(div().w_full().min_w_0().child(cell))
        }
    }

    let container = Rc::new(RefCell::new(Bounds::default()));
    let second_btn = Rc::new(RefCell::new(Bounds::default()));
    let window = cx.add_window({
        let container = container.clone();
        let second_btn = second_btn.clone();
        move |_, _| NarrowUserHost {
            container,
            second_btn,
        }
    });
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();

    let c = *container.borrow();
    let b = *second_btn.borrow();
    assert!(b.size.width > px(10.0), "branch button was not laid out");
    assert!(
        b.right() <= c.right() + px(0.5),
        "branch button overflowed narrow user bubble: button={b:?} container={c:?}"
    );
}
