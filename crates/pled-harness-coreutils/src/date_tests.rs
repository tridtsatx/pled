use super::interval_seconds;

#[test]
fn intervals_take_gnu_units() {
    let table: &[(&str, Option<f64>)] = &[
        ("2", Some(2.0)),
        ("0.5", Some(0.5)),
        (".5s", Some(0.5)),
        ("1.5m", Some(90.0)),
        ("2h", Some(7200.0)),
        ("1d", Some(86_400.0)),
        ("inf", Some(f64::INFINITY)),
        ("infinity", Some(f64::INFINITY)),
        ("", None),
        ("s", None),
        (".", None),
        ("-1", None),
        ("1e3", None),
        ("nan", None),
        ("1x", None),
        ("1.2.3", None),
    ];
    for &(text, want) in table {
        assert_eq!(interval_seconds(text), want, "{text:?}");
    }
}
