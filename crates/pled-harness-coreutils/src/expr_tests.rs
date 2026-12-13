use crate::test_util::sh;

fn expr(args: &[&str]) -> (String, i32) {
    sh("expr", args, None)
}

fn val(args: &[&str]) -> String {
    let (out, _) = expr(args);
    out.trim_end().to_string()
}

#[test]
fn arithmetic_and_precedence() {
    assert_eq!(val(&["1", "+", "2"]), "3");
    assert_eq!(val(&["2", "+", "3", "*", "4"]), "14");
    assert_eq!(val(&["(", "2", "+", "3", ")", "*", "4"]), "20");
    assert_eq!(val(&["7", "/", "2"]), "3");
    assert_eq!(val(&["-7", "%", "3"]), "-1");
    assert_eq!(val(&["10", "-", "3", "-", "2"]), "5");
}

#[test]
fn exit_status_follows_the_result() {
    assert_eq!(expr(&["1", "+", "1"]).1, 0);
    assert_eq!(expr(&["0"]).1, 1);
    assert_eq!(expr(&[""]).1, 1);
    assert_eq!(expr(&["abc"]).1, 0);
    assert_eq!(expr(&["3", "-", "3"]), ("0\n".to_string(), 1));
}

#[test]
fn comparisons_are_numeric_when_both_sides_are_numbers() {
    assert_eq!(val(&["10", ">", "9"]), "1");
    assert_eq!(val(&["abc", "<", "abd"]), "1");
    assert_eq!(val(&["10", "<", "9a"]), "1");
    assert_eq!(val(&["2", "=", "2"]), "1");
    assert_eq!(val(&["2", "!=", "2"]), "0");
    assert_eq!(val(&["2", ">=", "3"]), "0");
}

#[test]
fn logic_operators_return_an_operand() {
    assert_eq!(val(&["a", "|", "b"]), "a");
    assert_eq!(val(&["", "|", "b"]), "b");
    assert_eq!(val(&["0", "|", "0"]), "0");
    assert_eq!(val(&["a", "&", "b"]), "a");
    assert_eq!(val(&["0", "&", "b"]), "0");
    // the right side of a satisfied `|` is not evaluated
    assert_eq!(val(&["1", "|", "1", "/", "0"]), "1");
}

#[test]
fn regex_match_anchors_at_the_start() {
    assert_eq!(val(&["hello", ":", "hel"]), "3");
    assert_eq!(val(&["hello", ":", "ell"]), "0");
    assert_eq!(val(&["hello", ":", ".*"]), "5");
    assert_eq!(val(&["hello", ":", "\\(h.*\\)o"]), "hell");
    assert_eq!(val(&["hello", ":", "x\\(y\\)"]), "");
    assert_eq!(val(&["ab12", ":", "[a-z]*\\([0-9]*\\)"]), "12");
    assert_eq!(val(&["aa", ":", "\\(a\\)\\1"]), "a");
}

#[test]
fn string_functions() {
    assert_eq!(val(&["length", "héllo"]), "5");
    assert_eq!(val(&["substr", "hello", "2", "3"]), "ell");
    assert_eq!(val(&["substr", "hello", "0", "3"]), "");
    assert_eq!(val(&["index", "hello", "lo"]), "3");
    assert_eq!(val(&["index", "hello", "z"]), "0");
    assert_eq!(val(&["match", "hello", "h.*l"]), "4");
    assert_eq!(val(&["+", "length"]), "length");
    assert_eq!(val(&["+", "match", ":", "m"]), "1");
}

#[test]
fn errors_use_gnu_statuses() {
    assert_eq!(expr(&[]).1, 2);
    assert_eq!(expr(&["1", "+"]).1, 2);
    assert_eq!(expr(&["a", "+", "1"]).1, 2);
    assert_eq!(expr(&["1", "/", "0"]).1, 2);
    assert_eq!(expr(&["(", "1"]).1, 2);
    assert_eq!(expr(&["1", "2"]).1, 2);
    assert_eq!(expr(&["a", ":", "\\("]).1, 3);
    assert!(expr(&["9223372036854775807", "+", "1"]).0.is_empty());
}
