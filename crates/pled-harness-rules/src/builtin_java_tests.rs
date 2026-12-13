//! Tables for the built-in `java` pack.

use crate::builtin_tests::{check_excluded, check_table};

const MAIN: &str = "src/main/java/a/Svc.java";
const TEST_PATHS: &[&str] = &[
    "src/test/java/a/SvcTest.java",
    "a/SvcTest.java",
    "a/SvcTests.java",
    "a/SvcIT.java",
];

#[test]
fn java_no_empty_catch() {
    check_table(
        "java-no-empty-catch",
        MAIN,
        &[
            "} catch (IOException e) {}",
            "} catch (IOException | RuntimeException e) {\n}",
            "try { x(); } catch (Exception ex) { }",
        ],
        &[
            "} catch (IOException e) {\n    log.warn(\"x\", e);\n}",
            "} catch (IOException ignored) {}",
            "} catch (InterruptedException expected) {\n}",
            "} catch (Exception _) {}",
            "} catch (IOException e) {\n    // closing twice is harmless\n}",
            "} catch (IOException e) { /* best effort */ }",
            "// catch (Exception e) {}",
            "String s = \"catch (E e) {}\";",
        ],
    );
    check_excluded(
        "java-no-empty-catch",
        "} catch (Exception e) {}",
        TEST_PATHS,
    );
}

#[test]
fn java_no_string_identity_compare() {
    check_table(
        "java-no-string-identity-compare",
        MAIN,
        &[
            "if (name == \"admin\") {",
            "if (\"\" != s) {",
            "return s == \"\";",
        ],
        &[
            "if (\"admin\".equals(name)) {",
            "if (Objects.equals(a, b)) {",
            "String s = \"a == b\";",
            "if (c == '\"') {",
            "// if (s == \"x\")",
            "if (n == 0) {",
            "if (ch == \"x\".charAt(0)) {",
            "if (\"x\".charAt(0) == ch) {",
            "String s = \"x\" + y;",
        ],
    );
}

#[test]
fn java_no_print_stack_trace() {
    check_table(
        "java-no-print-stack-trace",
        MAIN,
        &["e.printStackTrace();", "    ex.printStackTrace( );"],
        &[
            "log.error(\"failed\", e);",
            "e.printStackTrace(writer);",
            "// e.printStackTrace();",
        ],
    );
    check_excluded(
        "java-no-print-stack-trace",
        "e.printStackTrace();",
        TEST_PATHS,
    );
}

#[test]
fn java_no_system_out() {
    check_table(
        "java-no-system-out",
        MAIN,
        &[
            "System.out.println(\"x\");",
            "System.err.printf(\"%d%n\", n);",
        ],
        &[
            "log.info(\"x\");",
            "PrintStream out = System.out;",
            "// System.out.println(x);",
            "String s = \"System.out.println(\";",
        ],
    );
    check_excluded(
        "java-no-system-out",
        "System.out.println(\"x\");",
        &["src/main/java/a/Main.java", "src/test/java/a/ATest.java"],
    );
}

#[test]
fn java_no_raw_collection() {
    check_table(
        "java-no-raw-collection",
        MAIN,
        &["List xs = new ArrayList();", "Map m = new HashMap(16);"],
        &[
            "List<String> xs = new ArrayList<>();",
            "var m = new HashMap<String, Integer>();",
            "// new ArrayList()",
            "MyArrayList x = new MyArrayList();",
        ],
    );
}

#[test]
fn java_no_legacy_collections() {
    check_table(
        "java-no-legacy-collections",
        MAIN,
        &[
            "Vector<String> v = new Vector<>();",
            "StringBuffer sb = new StringBuffer();",
            "new Hashtable<String, String>()",
        ],
        &[
            "StringBuilder sb = new StringBuilder();",
            "Deque<Integer> st = new ArrayDeque<>();",
            "new VectorStore()",
        ],
    );
}

#[test]
fn java_prefer_java_time() {
    check_table(
        "java-prefer-java-time",
        MAIN,
        &[
            "Date now = new Date();",
            "var f = new SimpleDateFormat(\"yyyy\");",
            "Calendar c = Calendar.getInstance();",
            "new java.util.Date(ts)",
        ],
        &[
            "Instant now = Instant.now();",
            "new java.sql.Date(ts)",
            "new DateRange(a, b)",
            "// new Date()",
        ],
    );
}
