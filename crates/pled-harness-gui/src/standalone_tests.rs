use std::cell::RefCell;
use std::rc::Rc;

use super::{GuiError, Startup, opened};

#[test]
fn missing_libraries_error_preserves_the_cause() {
    let error = GuiError::DisplayLibraries(
        "the X11 backend needs libxcb: cannot load libxcb.so.1: not found".to_string(),
    );
    let message = error.to_string();
    assert!(message.contains("libxcb.so.1"), "{message}");
}

#[gpui::test]
fn first_window_failure_is_returned_to_the_caller(cx: &mut gpui::TestAppContext) {
    let error = Rc::new(RefCell::new(None));
    cx.update(|cx| {
        cx.set_global(Startup {
            error: error.clone(),
            window_opened: false,
        });
        opened::<gpui::EmptyView>(Err(anyhow::anyhow!("display connection refused")), cx);
    });
    let error = error.borrow_mut().take().expect("startup failed");
    assert!(error.to_string().contains("display connection refused"));
}

#[gpui::test]
fn a_later_window_failure_does_not_change_the_launch_result(cx: &mut gpui::TestAppContext) {
    let error = Rc::new(RefCell::new(None));
    cx.update(|cx| {
        cx.set_global(Startup {
            error: error.clone(),
            window_opened: true,
        });
        opened::<gpui::EmptyView>(Err(anyhow::anyhow!("later window refused")), cx);
    });
    assert!(error.borrow().is_none());
}
