use axum::http::{HeaderMap, HeaderValue, header};

use super::Product;

#[test]
fn only_pled_ide_is_the_ide() {
    for ide in [
        "Pled-IDE/1.0.0 (linux; x86_64-v4)",
        "pled-ide/2",
        "Pled-IDE",
        " Pled-IDE/1",
    ] {
        assert_eq!(Product::from_user_agent(ide), Product::Ide, "{ide}");
    }
    for harness in [
        "Pled-Harness/1.2.0 (linux; x86_64-v4)",
        "Pled-Harness/1.1.0",
        "curl/8.5.0",
        "Wget/1.21",
        "Mozilla/5.0 (X11; Linux x86_64) Pled-IDE",
        "Pled-IDEA/1",
        "",
    ] {
        assert_eq!(
            Product::from_user_agent(harness),
            Product::Harness,
            "{harness}"
        );
    }
}

#[test]
fn a_missing_or_unreadable_header_is_the_harness() {
    let mut headers = HeaderMap::new();
    assert_eq!(Product::from_headers(&headers), Product::Harness);
    headers.insert(
        header::USER_AGENT,
        HeaderValue::from_static("Pled-IDE/1.0.0"),
    );
    assert_eq!(Product::from_headers(&headers), Product::Ide);
    headers.insert(
        header::USER_AGENT,
        HeaderValue::from_bytes(&[0xff, 0xfe]).unwrap(),
    );
    assert_eq!(Product::from_headers(&headers), Product::Harness);
}
