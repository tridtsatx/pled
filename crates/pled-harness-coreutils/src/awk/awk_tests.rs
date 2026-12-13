use std::path::Path;

use crate::UtilOutput;
use crate::test_util::run_in;

fn awk_in(cwd: &Path, args: &[&str], stdin: Option<&str>) -> UtilOutput {
    run_in(cwd, "awk", args, stdin)
}

/// Run with stdin text and expect exactly `expected` on stdout and exit 0.
fn check(args: &[&str], stdin: &str, expected: &str) {
    let out = awk_in(Path::new("."), args, Some(stdin));
    assert_eq!(out.code, 0, "awk {args:?}: {}", out.stderr);
    assert_eq!(out.stdout_lossy(), expected, "awk {args:?} on {stdin:?}");
}

fn fails(args: &[&str], stdin: &str) -> UtilOutput {
    let out = awk_in(Path::new("."), args, Some(stdin));
    assert_eq!(
        out.code,
        2,
        "awk {args:?} stdout {:?} stderr {:?}",
        out.stdout_lossy(),
        out.stderr
    );
    out
}

#[test]
fn one_liners() {
    let cases: &[(&[&str], &str, &str)] = &[
        (&["{print $1}"], "a b\nc d\n", "a\nc\n"),
        (&["-F:", "{print $2}"], "a:b:c\n", "b\n"),
        (&["-F", ":", "{print $2}"], "a:b:c\n", "b\n"),
        (&["-F[:;]", "{print $3}"], "a:b;c\n", "c\n"),
        (&["-F\\t", "{print $2}"], "a\tb c\td\n", "b c\n"),
        (&["-Ft", "{print $2}"], "a\tb\n", "b\n"),
        (&["-F,", "{print $NF, $(NF-1)}"], "a,b,c\n", "c b\n"),
        (&["BEGIN{FS=\",\"} {print $2}"], "a,b\n", "b\n"),
        (&["-v", "n=3", "BEGIN{print n+1}"], "", "4\n"),
        (&["-vn=3", "BEGIN{print n+1}"], "", "4\n"),
        (&["-v", "s=a\\tb", "BEGIN{print s}"], "", "a\tb\n"),
        (&["{s+=$1} END{print s}"], "1\n2\n3\n", "6\n"),
        (&["NR==2"], "a\nb\nc\n", "b\n"),
        (&["END{print NR}"], "a\nb\nc\n", "3\n"),
        (&["END{print $0}"], "a\nb\n", "b\n"),
        (&["{print NF}"], "a b c\n\n d\n", "3\n0\n1\n"),
        (&["{print length}"], "hello\n", "5\n"),
        (&["/b/,/d/"], "a\nb\nc\nd\ne\n", "b\nc\nd\n"),
        (&["$1 ~ /^a/"], "ab\nba\nac\n", "ab\nac\n"),
        (&["!/a/"], "a\nb\n", "b\n"),
        (&["!seen[$0]++"], "a\nb\na\nc\nb\n", "a\nb\nc\n"),
        (
            &["{c[$1]++} END{for(k in c) print k, c[k]}"],
            "a\nb\na\n",
            "a 2\nb 1\n",
        ),
        (&["{print; next} {print \"no\"}"], "a\n", "a\n"),
        (&["BEGIN{OFS=\"-\"} {$1=$1; print}"], "a b c\n", "a-b-c\n"),
        (&["{$2=\"X\"; print}"], "a b c\n", "a X c\n"),
        (&["{$2=\"\"; print}"], "a b c\n", "a  c\n"),
        (&["{NF=2; print}"], "a b c\n", "a b\n"),
        (&["{$5=\"e\"; print; print NF}"], "a b\n", "a b   e\n5\n"),
        (
            &["{print ($1 > 5 ? \"big\" : \"small\")}"],
            "3\n9\n",
            "small\nbig\n",
        ),
        (&["{print ($1 < $2)}"], "10 9\nabc abd\n", "0\n1\n"),
        (&["{print ($1 == $2)}"], "1.0 1\nabc abc\n", "1\n1\n"),
        (&["NR==1{getline x; print \"got \" x}"], "a\nb\n", "got b\n"),
        (&["{ if (/b/) print \"has b\" }"], "abc\nxyz\n", "has b\n"),
        (
            &["{ n = gsub(/a/, \"A\"); print n, $0 }"],
            "banana\n",
            "3 bAnAnA\n",
        ),
        (&["END{print x}", "x=7"], "", "7\n"),
        (&["{print > \"/dev/stdout\"}"], "a\n", "a\n"),
        (
            &["BEGIN{RS=\"\"}{print NR\": \"$1\"-\"$NF}"],
            "a b\nc\n\n\nd\n",
            "1: a-c\n2: d-d\n",
        ),
        (&["BEGIN{RS=\";\"}{print}"], "a;b;c\n", "a\nb\nc\n\n"),
        (&["BEGIN{RS=\"[0-9]+\"}{print}"], "a12b3c", "a\nb\nc\n"),
        (&["{print $1}"], "a\r\nb\r\n", "a\nb\n"),
        (&["BEGIN{FS=\"\"}{print $2, NF}"], "abc\n", "b 3\n"),
    ];
    for (args, stdin, expected) in cases {
        check(args, stdin, expected);
    }
}

#[test]
fn expressions_and_builtins() {
    let cases: &[(&str, &str)] = &[
        ("BEGIN{print 2^10, 2**3, -2^2, 2^3^2}", "1024 8 -4 512\n"),
        ("BEGIN{print 7%3, -7%3}", "1 -1\n"),
        (
            "BEGIN{x=0.1+0.2; print x; print 1e6; print 100000*100000; print 3/2}",
            "0.3\n1000000\n10000000000\n1.5\n",
        ),
        ("BEGIN{print int(3.9), int(-3.9)}", "3 -3\n"),
        (
            "BEGIN{print 1==1.0, \"a\"==\"a\", 2<10, \"2\"<\"10\"}",
            "1 1 1 0\n",
        ),
        ("BEGIN{print (\"10\" < \"9\")}", "1\n"),
        ("BEGIN{print x+0, \"[\" x \"]\"}", "0 []\n"),
        (
            "BEGIN{print \"3x\"+1, \"0x10\"+0, \".5\"+0, \"1e2\"+0, \" 12 \"+0}",
            "4 0 0.5 100 12\n",
        ),
        ("BEGIN{i=5; print i++, i, ++i, i--}", "5 6 7 7\n"),
        ("BEGIN{print 1 \" \" 2, 3+4 \"x\"}", "1 2 7x\n"),
        ("BEGIN{print(1)(2)}", "12\n"),
        ("BEGIN{print (1,2) > \"/dev/stdout\"}", "1 2\n"),
        ("BEGIN{printf(\"%s-%s\\n\", \"a\", \"b\")}", "a-b\n"),
        ("BEGIN{print length(\"héllo\"), length(12345)}", "5 5\n"),
        (
            "BEGIN{print substr(\"hello\",2,3), substr(\"hello\",0,2), substr(\"hello\",4), substr(\"hello\",-1,3), substr(\"hello\",1.5,2)}",
            "ell h lo h el\n",
        ),
        (
            "BEGIN{print index(\"hello\",\"ll\"), index(\"abc\",\"\"), index(\"abc\",\"z\")}",
            "3 0 0\n",
        ),
        ("BEGIN{print toupper(\"abc\") tolower(\"DEF\")}", "ABCdef\n"),
        (
            "BEGIN{n=split(\"a,b,c\",arr,\",\"); print n, arr[1], arr[3]}",
            "3 a c\n",
        ),
        (
            "BEGIN{n=split(\"a1b22c\",arr,/[0-9]+/); print n, arr[2], arr[3]}",
            "3 b c\n",
        ),
        (
            "BEGIN{n=split(\"  a  b \",arr); print n, arr[1], arr[2]}",
            "2 a b\n",
        ),
        (
            "BEGIN{print match(\"foobar\", /o+/), RSTART, RLENGTH, match(\"x\", /y/), RSTART, RLENGTH}",
            "2 2 2 0 0 -1\n",
        ),
        (
            "BEGIN{match(\"ab12\", /([a-z]+)([0-9]+)/, m); print m[1], m[2], m[0]}",
            "ab 12 ab12\n",
        ),
        ("BEGIN{s=\"abc\"; gsub(/x*/,\"-\",s); print s}", "-a-b-c-\n"),
        ("BEGIN{s=\"abc\"; gsub(/b*/,\"-\",s); print s}", "-a-c-\n"),
        ("BEGIN{s=\"foo\"; sub(/o+/,\"[&]\",s); print s}", "f[oo]\n"),
        ("BEGIN{s=\"a b\"; sub(/ /,\"\\\\&\",s); print s}", "a&b\n"),
        ("BEGIN{s=\"hello\"; gsub(/l/,\"L\",s); print s}", "heLLo\n"),
        (
            "BEGIN{print gensub(/(a)(b)/, \"\\\\2\\\\1\", \"g\", \"abab\"), gensub(/a/, \"X\", 2, \"aaa\")}",
            "baba aXa\n",
        ),
        (
            "BEGIN{print (\"a.b\" ~ /a\\.b/), (\"axb\" ~ /a\\.b/), (\"a+\" ~ /a[+]/), (\"ab\" ~ /^(a|b)+$/), (\"a{2}\" ~ /a{2}/), (\"aa\" ~ /^a{2}$/)}",
            "1 0 1 1 0 1\n",
        ),
        (
            "BEGIN{print (\"]\" ~ /[]]/), (\"x\" ~ /[[:alpha:]]/), (\"5\" ~ /[[:digit:]]/), (\"/\" ~ /[/]/), (\"a/b\" ~ /a\\/b/)}",
            "1 1 1 1 1\n",
        ),
        (
            "BEGIN{print (\"a.b\" ~ \"a\\\\.b\"), (\"axb\" ~ \"a\\\\.b\"), (\"a\\nb\" ~ /a.b/)}",
            "1 0 1\n",
        ),
        ("BEGIN{print ((\"a\" ~ /^*/) + 0)}", "0\n"),
        (
            "BEGIN{print sin(0), cos(0), exp(0), log(1), sqrt(16), atan2(0,1)}",
            "0 1 1 0 4 0\n",
        ),
        (
            "BEGIN{srand(1); a=rand(); srand(1); b=rand(); print (a==b), (a>=0 && a<1)}",
            "1 1\n",
        ),
        ("BEGIN{print (systime() > 1000000000)}", "1\n"),
        ("BEGIN{a[1];a[2]; print length(a)}", "2\n"),
        (
            "BEGIN{a[\"x\"]; if(\"x\" in a) print \"yes\"; delete a[\"x\"]; if(!(\"x\" in a)) print \"no\"}",
            "yes\nno\n",
        ),
        (
            "BEGIN{a[1,2]=3; for(k in a){split(k,p,SUBSEP); print p[1], p[2]}; print ((1,2) in a)}",
            "1 2\n1\n",
        ),
        ("BEGIN{a[1];a[2]; delete a; print length(a)}", "0\n"),
        (
            "BEGIN{while(i<3){i++; if(i==2)continue; print i}}",
            "1\n3\n",
        ),
        ("BEGIN{do{i++}while(i<5); print i}", "5\n"),
        ("BEGIN{for(i=0;i<3;i++) s=s i; print s}", "012\n"),
        ("BEGIN{for(;;){if(++n>3)break}; print n}", "4\n"),
        ("BEGIN{if (0) print 1; else print 2}", "2\n"),
        (
            "BEGIN { if (!(3 in a)) print \"none\"; else print \"has\" }",
            "none\n",
        ),
        (
            "function fact(n){return n<=1?1:n*fact(n-1)} BEGIN{print fact(10)}",
            "3628800\n",
        ),
        (
            "function fill(a){a[\"x\"]=1} BEGIN{fill(arr); print arr[\"x\"]}",
            "1\n",
        ),
        (
            "function f(a,  loc){loc=a*2; return loc} BEGIN{loc=5; print f(2), loc}",
            "4 5\n",
        ),
        (
            "BEGIN {\n  x = 1   # comment\n  if (x == 1)\n     print \"one\"\n  else\n     print \"other\"\n  for (i = 0; i < 2; i++) {\n     s = s i\n  }\n  print s\n}\n",
            "one\n01\n",
        ),
        ("BEGIN { a = 1 + 2; b = (a &&\n 1); print a, b }", "3 1\n"),
        ("BEGIN{exit} END{print \"end\"}", "end\n"),
    ];
    for (program, expected) in cases {
        let out = awk_in(Path::new("."), &[program], Some(""));
        assert_eq!(out.code, 0, "{program}: {}", out.stderr);
        if !expected.is_empty() {
            assert_eq!(out.stdout_lossy(), *expected, "{program}");
        }
    }
}

#[test]
fn printf_formats() {
    let cases: &[(&str, &str)] = &[
        (
            "BEGIN{printf \"%5.2f|%-4d|%s|%c|%x\\n\", 3.14159, 42, \"hi\", 65, 255}",
            " 3.14|42  |hi|A|ff\n",
        ),
        (
            "BEGIN{printf \"%03d|%+d|% d|%5s|%-5s|%.3s|\\n\", 7, 5, 5, \"ab\", \"ab\", \"abcdef\"}",
            "007|+5| 5|   ab|ab   |abc|\n",
        ),
        (
            "BEGIN{printf \"%e %E %g %g %G\\n\", 1234.5, 0.00012, 0.0001234, 1e10, 1e-10}",
            "1.234500e+03 1.200000E-04 0.0001234 1e+10 1E-10\n",
        ),
        (
            "BEGIN{printf \"%o %X %#x %#o %u\\n\", 8, 255, 255, 8, 7}",
            "10 FF 0xff 010 7\n",
        ),
        ("BEGIN{printf \"%d %s\\n\", \"12abc\", 12.0}", "12 12\n"),
        ("BEGIN{printf \"%c%c\\n\", 72, \"ello\"}", "He\n"),
        (
            "BEGIN{printf \"%*d|%-*d|%.*f\\n\", 5, 42, 4, 7, 2, 3.14159}",
            "   42|7   |3.14\n",
        ),
        (
            "BEGIN{printf \"%.2f %.0f %.0f %.0f\\n\", 2.675, 0.5, 1.5, 2.5}",
            "2.67 0 2 2\n",
        ),
        ("BEGIN{printf \"%5.1f%%\\n\", 99.44}", " 99.4%\n"),
        ("BEGIN{printf \"%d\\n\", 2^53}", "9007199254740992\n"),
        (
            "BEGIN{printf \"%s %s\\n\", 1e300*1e300, -1e300*1e300}",
            "inf -inf\n",
        ),
        ("BEGIN{x = sprintf(\"%05.1f\", -2.5); print x}", "-02.5\n"),
        (
            "BEGIN{CONVFMT=\"%.2g\"; a = 3.14159; b = a \"\"; print b}",
            "3.1\n",
        ),
        ("BEGIN{OFMT=\"%.2f\"; print 3.14159, 10}", "3.14 10\n"),
    ];
    for (program, expected) in cases {
        let out = awk_in(Path::new("."), &[program], Some(""));
        assert_eq!(out.code, 0, "{program}: {}", out.stderr);
        assert_eq!(out.stdout_lossy(), *expected, "{program}");
    }
}

#[test]
fn files_resolve_against_cwd() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cwd = dir.path();
    std::fs::write(cwd.join("a.txt"), "1\n2\n").expect("write");
    std::fs::write(cwd.join("b.txt"), "3\n").expect("write");

    let out = awk_in(
        cwd,
        &[
            "FNR==1{print FILENAME} {s+=$1} END{print s, NR}",
            "a.txt",
            "b.txt",
        ],
        None,
    );
    assert_eq!(out.stdout_lossy(), "a.txt\nb.txt\n6 3\n", "{}", out.stderr);

    let out = awk_in(cwd, &["{print x $0}", "x=>", "a.txt"], None);
    assert_eq!(out.stdout_lossy(), ">1\n>2\n");

    let out = awk_in(
        cwd,
        &[
            "BEGIN{while((getline line < \"a.txt\")>0) n+=line; print n; print (getline z < \"nope.txt\")}",
        ],
        None,
    );
    assert_eq!(out.stdout_lossy(), "3\n-1\n", "{}", out.stderr);

    let out = awk_in(
        cwd,
        &[
            "{print $1 * 2 > \"out.txt\"} END{close(\"out.txt\"); while((getline l < \"out.txt\")>0) print \"r\" l}",
            "a.txt",
        ],
        None,
    );
    assert_eq!(out.stdout_lossy(), "r2\nr4\n", "{}", out.stderr);
    assert_eq!(
        std::fs::read_to_string(cwd.join("out.txt")).expect("out"),
        "2\n4\n"
    );

    let out = awk_in(cwd, &["BEGIN{print \"x\" >> \"out.txt\"}"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        std::fs::read_to_string(cwd.join("out.txt")).expect("out"),
        "2\n4\nx\n"
    );

    std::fs::write(cwd.join("p.awk"), "BEGIN { print \"from file\" }\n").expect("write");
    let out = awk_in(cwd, &["-f", "p.awk"], None);
    assert_eq!(out.stdout_lossy(), "from file\n");

    let out = awk_in(cwd, &["NR==1", "-"], Some("s\nt\n"));
    assert_eq!(out.stdout_lossy(), "s\n");

    let out = awk_in(cwd, &["{print}", "missing.txt"], None);
    assert_eq!(out.code, 2);
    assert!(
        out.stderr.contains("cannot open `missing.txt`"),
        "{}",
        out.stderr
    );

    let out = awk_in(cwd, &["{print $1 > \"/dev/stderr\"}", "b.txt"], None);
    assert_eq!(out.stderr, "3\n");
    assert_eq!(out.stdout_lossy(), "");

    let out = awk_in(cwd, &["FNR==1{nextfile} {print}", "a.txt", "b.txt"], None);
    assert_eq!(out.stdout_lossy(), "");
}

#[test]
fn exit_status() {
    let out = awk_in(Path::new("."), &["BEGIN{exit 3} END{print \"end\"}"], None);
    assert_eq!((out.code, out.stdout_lossy().as_str()), (3, "end\n"));
    let out = awk_in(Path::new("."), &["{exit 1} END{exit}"], Some("a\n"));
    assert_eq!(out.code, 1);
}

#[test]
fn syntax_error_exits_2() {
    for program in [
        "BEGIN { x = }",
        "BEGIN { print ",
        "{ print $1 ",
        "BEGIN { if }",
        "BEGIN { print \"x }",
        "BEGIN { @ }",
        "BEGIN { return 1 }",
    ] {
        let out = fails(&[program], "");
        assert!(
            out.stderr.starts_with("awk: syntax error"),
            "{program}: {}",
            out.stderr
        );
        assert!(out.stdout.is_empty());
    }
    let out = fails(&["BEGIN { x = 1 }\nBEGIN { y = ) }"], "");
    assert!(out.stderr.contains("source line 2"), "{}", out.stderr);
}

#[test]
fn processes_are_never_spawned() {
    for program in [
        "BEGIN { system(\"echo hi\") }",
        "BEGIN { print \"x\" | \"cat\" }",
        "BEGIN { \"date\" | getline d }",
        "BEGIN { printf \"x\" | \"cat\" }",
    ] {
        let out = fails(&[program], "");
        assert!(
            out.stderr.contains("running commands is not supported"),
            "{program}: {}",
            out.stderr
        );
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn runtime_errors_keep_earlier_output() {
    let out = fails(&["BEGIN{print \"a\"; print 1/0}"], "");
    assert_eq!(out.stdout_lossy(), "a\n");
    assert!(out.stderr.contains("division by zero"));
    let out = fails(&["BEGIN { printf \"%s %s\\n\", \"a\" }"], "");
    assert!(
        out.stderr.contains("not enough arguments"),
        "{}",
        out.stderr
    );
    let out = fails(&["BEGIN { foo(1) }"], "");
    assert!(
        out.stderr.contains("calling undefined function foo"),
        "{}",
        out.stderr
    );
    let out = fails(&["BEGIN { a[1] = 1; a = 2 }"], "");
    assert!(out.stderr.contains("array"), "{}", out.stderr);
    let out = fails(&["BEGIN { x = 1; x[1] = 2 }"], "");
    assert!(out.stderr.contains("scalar"), "{}", out.stderr);
    let out = fails(&["BEGIN { print /(/ }"], "");
    assert!(
        out.stderr.contains("regular expression") || out.stderr.contains("syntax error"),
        "{}",
        out.stderr
    );
}

#[test]
fn usage_errors_exit_2() {
    fails(&["-z", "BEGIN{}"], "");
    fails(&[], "");
    fails(&["-v", "novalue", "BEGIN{}"], "");
    fails(&["-f", "no-such-file.awk"], "");
}

#[test]
fn resource_limits() {
    let out = fails(&["BEGIN{while(1) print \"xxxxxxxxxx\"}"], "");
    assert!(out.stderr.contains("output limit"), "{}", out.stderr);
    assert!(out.stdout.len() <= crate::MAX_OUTPUT_BYTES);
    assert!(out.truncated);
    let out = fails(&["BEGIN{s=\"x\"; while(1) s = s s}"], "");
    assert!(out.stderr.contains("string longer"), "{}", out.stderr);
    let out = fails(&["function f(n){return f(n+1)} BEGIN{f(1)}"], "");
    assert!(out.stderr.contains("nested"), "{}", out.stderr);
    let out = fails(&["BEGIN{$(2000000)=1}"], "");
    assert!(out.stderr.contains("too large"), "{}", out.stderr);
    let deep = format!("BEGIN {{ x = {}1{} }}", "(".repeat(500), ")".repeat(500));
    let out = fails(&[&deep], "");
    assert!(out.stderr.contains("nesting too deep"), "{}", out.stderr);
}

#[test]
fn step_limit_stops_endless_loops() {
    let program = super::parse::parse_program("BEGIN { while (1) i++ }").expect("parse");
    let mut interp =
        super::interp::Interp::new(&program, super::io::Io::new(".".into(), None, None));
    interp.max_steps = 10_000;
    assert_eq!(interp.run(), 2);
    assert!(
        interp.io.stderr.contains("step limit"),
        "{}",
        interp.io.stderr
    );
}

#[test]
fn registered_as_util() {
    assert!(crate::is_supported("awk"));
    assert!(
        !crate::is_read_only("awk"),
        "awk can write files, so the read-only tool must not offer it"
    );
}
