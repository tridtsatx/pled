use super::Usage;

#[test]
fn saturating_sub_is_field_wise_and_floors_at_zero() {
    let total = Usage {
        input_tokens: 300,
        output_tokens: 40,
        reasoning_tokens: 5,
        cache_read_tokens: 200,
        cache_write_tokens: 0,
    };
    let counted = Usage {
        input_tokens: 100,
        output_tokens: 50,
        cache_read_tokens: 100,
        ..Usage::default()
    };
    assert_eq!(
        total.saturating_sub(counted),
        Usage {
            input_tokens: 200,
            output_tokens: 0,
            reasoning_tokens: 5,
            cache_read_tokens: 100,
            cache_write_tokens: 0,
        }
    );
    assert_eq!(total.saturating_sub(total), Usage::default());
}
