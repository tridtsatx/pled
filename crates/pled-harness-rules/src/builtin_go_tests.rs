//! Tables for the built-in `go` pack.

use crate::builtin_tests::{check_excluded, check_table};

const LIB: &str = "internal/store/store.go";
const MAIN_PATHS: &[&str] = &["main.go", "cmd/tool/main.go", "cmd/tool/run.go"];
const TEST_PATHS: &[&str] = &["internal/store/store_test.go", "x/testdata/a.go"];

#[test]
fn go_no_empty_err_check() {
    check_table(
        "go-no-empty-err-check",
        LIB,
        &[
            "if err != nil {}",
            "if err != nil {\n}",
            "if err := f(); err != nil {\n\t}",
            "if _, err := w.Write(b); err != nil { }",
        ],
        &[
            "if err != nil {\n\treturn err\n}",
            "if err != nil {\n\t// already logged by the callee\n}",
            "if err != nil {} // best effort",
            "if err == nil {}",
            "// if err != nil {}",
            "s := \"if err != nil {}\"",
        ],
    );
}

#[test]
fn go_no_return_nil_on_err() {
    check_table(
        "go-no-return-nil-on-err",
        LIB,
        &[
            "if err != nil {\n\treturn nil\n}",
            "if err != nil {\n\treturn nil, nil\n}",
            "if err != nil { return nil }",
        ],
        &[
            "if err != nil {\n\treturn nil, err\n}",
            "if err != nil {\n\treturn nil // missing config is fine\n}",
            "if err != nil {\n\treturn nilOrDefault()\n}",
            "if err == nil {\n\treturn nil\n}",
            "if errors.Is(err, fs.ErrNotExist) {\n\treturn nil\n}",
        ],
    );
    check_excluded(
        "go-no-return-nil-on-err",
        "if err != nil {\n\treturn nil\n}",
        TEST_PATHS,
    );
}

#[test]
fn go_wrap_with_w() {
    check_table(
        "go-wrap-with-w",
        LIB,
        &[
            "return fmt.Errorf(\"open %s: %v\", path, err)",
            "return nil, fmt.Errorf(\"read: %s\", err)",
        ],
        &[
            "return fmt.Errorf(\"open %s: %w\", path, err)",
            "return fmt.Errorf(\"bad size %v\", n)",
            "return fmt.Errorf(\"%v failed: %w\", name, err)",
            "// return fmt.Errorf(\"x: %v\", err)",
            "return fmt.Errorf(\"x: %v\", errCount)",
            "/* return fmt.Errorf(\"x: %v\", err) */",
            "/*\nreturn fmt.Errorf(\"x: %v\", err)\n*/",
            "return fmt.Errorf(\"failed\", err)",
        ],
    );
}

#[test]
fn go_no_error_string_compare() {
    check_table(
        "go-no-error-string-compare",
        LIB,
        &[
            "if err.Error() == \"not found\" {",
            "if strings.Contains(err.Error(), \"timeout\") {",
            "if msg != e.Error() {",
        ],
        &[
            "if errors.Is(err, ErrNotFound) {",
            "log.Printf(\"%s\", err.Error())",
            "// err.Error() == \"x\"",
        ],
    );
    check_excluded(
        "go-no-error-string-compare",
        "if err.Error() == \"x\" {",
        TEST_PATHS,
    );
}

#[test]
fn go_errors_new_sprintf() {
    check_table(
        "go-errors-new-sprintf",
        LIB,
        &["return errors.New(fmt.Sprintf(\"bad %d\", n))"],
        &[
            "return fmt.Errorf(\"bad %d\", n)",
            "var ErrX = errors.New(\"x\")",
        ],
    );
}

#[test]
fn go_no_exit_in_lib() {
    check_table(
        "go-no-exit-in-lib",
        LIB,
        &["log.Fatal(err)", "log.Fatalf(\"x: %v\", err)", "os.Exit(1)"],
        &[
            "return err",
            "slog.Error(\"x\", \"err\", err)",
            "// os.Exit(1)",
        ],
    );
    check_excluded("go-no-exit-in-lib", "os.Exit(1)", MAIN_PATHS);
    check_excluded("go-no-exit-in-lib", "os.Exit(1)", TEST_PATHS);
}

#[test]
fn go_no_fmt_print() {
    check_table(
        "go-no-fmt-print",
        LIB,
        &["fmt.Println(x)", "fmt.Printf(\"%d\\n\", n)", "fmt.Print(x)"],
        &[
            "fmt.Fprintf(w, \"%d\", n)",
            "s := fmt.Sprintf(\"%d\", n)",
            "slog.Info(\"x\")",
            "// fmt.Println(x)",
        ],
    );
    check_excluded("go-no-fmt-print", "fmt.Println(x)", MAIN_PATHS);
    check_excluded("go-no-fmt-print", "fmt.Println(x)", TEST_PATHS);
}

#[test]
fn go_no_ioutil() {
    check_table(
        "go-no-ioutil",
        LIB,
        &[
            "import \"io/ioutil\"",
            "\t\"io/ioutil\"",
            "\tiu \"io/ioutil\"",
        ],
        &["\t\"io\"", "\t\"os\"", "data, err := os.ReadFile(p)"],
    );
}

#[test]
fn go_prefer_any() {
    check_table(
        "go-prefer-any",
        LIB,
        &[
            "func f(v interface{}) {}",
            "m := map[string]interface{}{}",
            "var x interface { }",
        ],
        &[
            "func f(v any) {}",
            "type Reader interface {",
            "type R interface{ Read() }",
            "// interface{}",
            "tag := `json:\"interface{}\"`",
        ],
    );
}

#[test]
fn go_raw_strings_are_masked() {
    // A backslash inside a raw string does not escape the closing backtick.
    check_table(
        "go-prefer-any",
        LIB,
        &["sep := `\\`; var v interface{}"],
        &["sep := `\\`; s := `interface{}`"],
    );
}
