use super::*;

fn image(len: usize) -> PreparedImagePayload {
    PreparedImagePayload {
        label: "p1#1".into(),
        page: 1,
        mime: "image/png".into(),
        width: 1,
        height: 1,
        data_base64: "A".repeat(len),
    }
}

#[test]
fn admits_until_the_cap_then_refuses_everything_after() {
    let mut budget = ImageBudget::new(100);
    assert!(budget.admit(&image(60)));
    assert!(!budget.admit(&image(60)), "over the remaining 40");
    assert!(!budget.admit(&image(1)), "admission ended with the refusal");
}
