use super::{STDIN_ALWAYS, STDIN_FILTERS, STDIN_NEVER, path_operands, reads_stdin};

fn paths(name: &str, args: &[&str]) -> Vec<String> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    path_operands(name, &args)
}

#[test]
fn file_operands_are_found() {
    assert_eq!(paths("wc", &["-l", "a.rs", "b.rs"]), vec!["a.rs", "b.rs"]);
    assert_eq!(paths("head", &["-n", "5", "f"]), vec!["f"]);
    assert_eq!(paths("head", &["-5", "f"]), vec!["f"]);
    assert_eq!(paths("cut", &["-d", "/", "-f1", "p"]), vec!["p"]);
    assert_eq!(paths("sort", &["-k", "2,2", "-t", ",", "f"]), vec!["f"]);
    assert_eq!(paths("tree", &["-L", "2", "src"]), vec!["src"]);
    assert_eq!(paths("stat", &["-c", "%s", "f"]), vec!["f"]);
}

#[test]
fn new_utilities_scan_their_operands() {
    assert_eq!(
        paths("grep", &["-n", "x", "a.txt", "b.txt"]),
        vec!["a.txt", "b.txt"]
    );
    assert_eq!(paths("grep", &["-e", "x", "f"]), vec!["f"]);
    assert_eq!(paths("cat", &["-n", "f"]), vec!["f"]);
    assert_eq!(paths("find", &["src", "-name", "*.rs"]), vec!["src"]);
    assert_eq!(paths("ls", &["-l", "d"]), vec!["d"]);
    assert_eq!(paths("mkdir", &["-p", "a/b"]), vec!["a/b"]);
    assert!(paths("echo", &["hi"]).is_empty());
    assert!(paths("printf", &["%s", "hi"]).is_empty());
}

#[test]
fn scripts_and_filters_are_not_paths() {
    assert_eq!(paths("sed", &["-n", "/a/p", "f"]), vec!["f"]);
    assert_eq!(paths("sed", &["-e", "s/a/b/", "f"]), vec!["f"]);
    assert_eq!(paths("jq", &["-r", ".a", "f.json"]), vec!["f.json"]);
    assert_eq!(
        paths("jq", &["--arg", "x", "1", ".a"]),
        Vec::<String>::new()
    );
    assert!(paths("tr", &["a-z", "A-Z"]).is_empty());
    assert!(paths("basename", &["/a/b"]).is_empty());
}

#[test]
fn value_options_of_the_newer_utilities_are_skipped() {
    assert_eq!(paths("grep", &["-A", "2", "x", "f.txt"]), vec!["f.txt"]);
    assert_eq!(paths("grep", &["-C3", "x", "f.txt"]), vec!["f.txt"]);
    assert_eq!(
        paths("xargs", &["-I", "{}", "cat", "{}"]),
        vec!["cat", "{}"]
    );
    assert_eq!(paths("touch", &["-d", "2024-01-01", "f"]), vec!["f"]);
    assert_eq!(paths("od", &["-t", "x1", "-j", "2", "f"]), vec!["f"]);
    assert_eq!(paths("cmp", &["-n", "5", "a", "b"]), vec!["a", "b"]);
    assert!(paths("seq", &["1", "3"]).is_empty());
    assert!(paths("expr", &["1", "+", "2"]).is_empty());
    assert!(paths("uname", &["-a"]).is_empty());
}

#[test]
fn every_utility_says_whether_it_reads_stdin() {
    for name in crate::UTILS {
        let places = [STDIN_FILTERS, STDIN_ALWAYS, STDIN_NEVER]
            .iter()
            .filter(|list| list.contains(name))
            .count();
        assert_eq!(places, 1, "{name}: in {places} stdin lists");
    }
}

#[test]
fn awk_reads_stdin_without_files() {
    let args = |a: &[&str]| -> Vec<String> { a.iter().map(|s| s.to_string()).collect() };
    assert!(reads_stdin("awk", &args(&["{print $1}"])));
    assert!(reads_stdin(
        "awk",
        &args(&["-F:", "-v", "x=1", "{print}", "n=2"])
    ));
    assert!(reads_stdin("awk", &args(&["-f", "p.awk"])));
    assert!(!reads_stdin("awk", &args(&["{print}", "f.txt"])));
    assert_eq!(
        paths("awk", &["-F", ",", "{print}", "x=1", "a.csv"]),
        vec!["a.csv"]
    );
    assert!(reads_stdin("tee", &args(&["f"])));
    assert!(!reads_stdin("seq", &args(&["3"])));
    assert!(reads_stdin("od", &args(&["-c"])));
}
