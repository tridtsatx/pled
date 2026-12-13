//! Input size limits.

use super::*;
use tokio::io::BufReader;

#[tokio::test]
async fn bounded_input_rejects_oversized_line() {
    let payload = vec![b'x'; MAX_NDJSON_LINE + 1];
    let mut reader = BufReader::new(payload.as_slice());
    let mut line = Vec::new();

    assert!(matches!(
        read_input_line(&mut reader, &mut line).await,
        Err(InputLineError::Overflow)
    ));
}
