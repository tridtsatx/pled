use pled_harness_types::SessionId;

use super::*;

#[test]
fn plain_snippet_drops_only_the_match_markers() {
    assert_eq!(
        plain_snippet("we fixed \u{1}a[0]\u{2} in the \u{1}socket\u{2}"),
        "we fixed a[0] in the socket"
    );
}

fn refusal(id: &str, why: &str) -> BulkSessionFailure {
    BulkSessionFailure {
        session: SessionId::new(id),
        message: why.to_string(),
    }
}

#[test]
fn a_bulk_summary_is_one_line_per_outcome() {
    use BulkSessionOp::{Archive, Delete};

    assert_eq!(
        bulk_summary(Archive, 3, &[]),
        (ToastLevel::Success, "archived 3 sessions".to_string())
    );
    assert_eq!(
        bulk_summary(Delete, 1, &[]),
        (ToastLevel::Success, "deleted 1 session".to_string())
    );
    let busy = [
        refusal("a", "session a is open in a client"),
        refusal("b", "x"),
    ];
    assert_eq!(
        bulk_summary(Delete, 2, &busy),
        (
            ToastLevel::Warn,
            "deleted 2 sessions, 2 failed: session a is open in a client".to_string()
        )
    );
    assert_eq!(
        bulk_summary(Archive, 0, &busy[..1]),
        (
            ToastLevel::Error,
            "could not archive 1 session: session a is open in a client".to_string()
        )
    );
}
