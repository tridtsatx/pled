use super::*;

fn file(path: &str, pled: bool) -> LinkTarget {
    LinkTarget::File {
        path: path.to_owned(),
        pled,
        line: None,
    }
}

fn targets(text: &str, code: &[Range<usize>]) -> Vec<(String, LinkTarget)> {
    text_links(text, code)
        .into_iter()
        .map(|link| (text[link.range].to_owned(), link.target))
        .collect()
}

#[test]
fn pled_links_bare_paths_and_urls_in_prose() {
    let text = "Wrote pled://file/out/report.html (see src/main.rs:12, Cargo.toml.) at http://localhost:3000/.";
    assert_eq!(
        targets(text, &[]),
        vec![
            (
                "pled://file/out/report.html".into(),
                file("out/report.html", true)
            ),
            (
                "src/main.rs:12".into(),
                LinkTarget::File {
                    path: "src/main.rs".into(),
                    pled: false,
                    line: Some(12)
                }
            ),
            ("Cargo.toml".into(), file("Cargo.toml", false)),
            (
                "http://localhost:3000/".into(),
                LinkTarget::Web("http://localhost:3000/".into())
            ),
        ]
    );
}

#[test]
fn inline_code_counts_as_one_path_and_hides_its_words() {
    let text = "edit  /tmp/a b.txt  then run cargo test";
    let code = [Range { start: 4, end: 20 }];
    let found = targets(text, &code);
    // The code span holds a space: not a path. Its words are not looked at one by one.
    assert!(found.is_empty(), "{found:?}");

    let text = "open docs/guide.md now";
    assert_eq!(
        targets(text, &[Range { start: 5, end: 18 }]),
        vec![("docs/guide.md".into(), file("docs/guide.md", false))]
    );
}

#[test]
fn words_that_are_not_paths() {
    for word in [
        "e.g",
        "v1.2",
        "3.14",
        "--flag",
        "*.rs",
        "foo()",
        "a=b",
        "https://",
        "word",
        "/",
        "..",
        "//comment",
        "$HOME/x",
        r"\n",
    ] {
        assert!(!looks_like_path(word), "{word}");
    }
    for word in [
        "/etc/hosts",
        "~/notes.md",
        "./run.sh",
        "../x",
        "src/lib.rs",
        ".env",
        "README.md",
        "node_modules/@types/node",
        "src/",
        r"C:\dir",
        r"\\server\share",
        "//server/share",
    ] {
        assert!(looks_like_path(word), "{word}");
    }
}

#[test]
fn clicked_links_lead_to_files_or_not() {
    assert_eq!(
        file_target("pled://file//tmp/a.png"),
        Some("/tmp/a.png".into())
    );
    assert_eq!(
        file_target("pled://file/out/r.md:4"),
        Some("out/r.md".into())
    );
    assert_eq!(
        file_target("file:///tmp/my%20page.html"),
        Some("/tmp/my page.html".into())
    );
    assert_eq!(file_target("file://localhost/etc/x"), Some("/etc/x".into()));
    assert_eq!(file_target("src/main.rs#L3"), Some("src/main.rs".into()));
    assert_eq!(file_target("README:12"), Some("README".into()));
    for url in [
        "https://example.com",
        "mailto:a@b.c",
        "#section",
        "pled://",
        "pled://file/",
        "pled://docs/subagents",
        "tel:+15551234",
    ] {
        assert_eq!(file_target(url), None, "{url}");
    }
}

#[test]
fn kinds_names_and_urls() {
    assert_eq!(file_kind("/x/Shot.PNG"), FileKind::Image);
    assert_eq!(file_kind("site/index.html"), FileKind::Html);
    assert_eq!(file_kind("Makefile"), FileKind::Text);
    assert_eq!(file_name("/a/b/c.txt"), "c.txt");
    assert_eq!(file_name("/a/b/"), "b");
    assert_eq!(
        file_url("/tmp/my page#1.html"),
        "file:///tmp/my%20page%231.html"
    );
}

#[test]
fn windows_paths_become_file_urls() {
    assert_eq!(file_url(r"C:\x\a b.html"), "file:///C:/x/a%20b.html");
    assert_eq!(
        file_url(r"C:\Users\Миша\Тест папка\игра.html"),
        "file:///C:/Users/%D0%9C%D0%B8%D1%88%D0%B0/%D0%A2%D0%B5%D1%81%D1%82%20%D0%BF%D0%B0%D0%BF%D0%BA%D0%B0/%D0%B8%D0%B3%D1%80%D0%B0.html"
    );
    // A network share names its host in the URL; a verbatim path (what Windows' `canonicalize`
    // answers) is shown without its prefix by the daemon, so it never reaches here.
    assert_eq!(
        file_url(r"\\srv\share\a b.html"),
        "file://srv/share/a%20b.html"
    );
    for (input, path) in [
        (r"C:\dir", "C:/dir"),
        (
            r"c:\Users\Миша\Тест папка\игра.html",
            "c:/Users/Миша/Тест папка/игра.html",
        ),
        (r"\\srv\share\a b.html", "//srv/share/a b.html"),
        ("//localhostx/share/Файл", "//localhostx/share/Файл"),
        ("//server/share", "//server/share"),
    ] {
        let url = file_url(input);
        for suffix in ["", ":12:3", "#L42"] {
            let link = format!("{url}{suffix}");
            assert_eq!(file_target(&link).as_deref(), Some(path), "{link}");
        }
    }
    assert_eq!(file_name(r"C:\dir\Файл.txt"), "Файл.txt");
    let code = r"C:\Тест папка\dir:42:7";
    assert_eq!(
        targets(code, std::slice::from_ref(&(0..code.len()))),
        vec![(
            code.into(),
            LinkTarget::File {
                path: r"C:\Тест папка\dir".into(),
                pled: false,
                line: Some(42)
            }
        )]
    );
    assert_eq!(
        targets(r"C:\dir", &[]),
        vec![(r"C:\dir".into(), file(r"C:\dir", false))]
    );
}

#[test]
fn loopback_hosts() {
    for url in [
        "http://localhost:3000",
        "http://app.localhost/x",
        "https://127.0.0.1:8443/",
        "http://[::1]:8000",
        "http://0.0.0.0:5173",
        "http://user@localhost/",
    ] {
        assert!(is_loopback(url), "{url}");
    }
    for url in [
        "https://example.com",
        "http://192.168.1.4:3000",
        "http://localhostx.dev",
    ] {
        assert!(!is_loopback(url), "{url}");
    }
}

#[test]
fn preview_gating_by_window() {
    assert_eq!(preview_blocked("https://example.com", true), None);
    assert_eq!(preview_blocked("http://localhost:3000", false), None);
    assert!(preview_blocked("http://localhost:3000", true).is_some());
    assert_eq!(preview_blocked("file:///tmp/a.html", false), None);
    assert!(preview_blocked("file:///tmp/a.html", true).is_some());
    assert!(preview_blocked("mailto:a@b.c", false).is_some());
}

fn web(url: &str) -> LinkTarget {
    LinkTarget::Web(url.to_owned())
}

#[test]
fn web_links_keep_their_whole_path() {
    for url in [
        "http://localhost:8080/игра/index.html",
        "http://localhost:8080/%D0%B8%D0%B3%D1%80%D0%B0/index.html",
        "http://localhost:8080/game/index.html?level=2&mode=a#start",
        "http://127.0.0.1:5173/_next/page_one/index.html",
        "https://en.wikipedia.org/wiki/Rust_(language)",
    ] {
        for text in [
            format!("Open {url}"),
            format!("Open {url}."),
            format!("Open {url}, then reload"),
            format!("Open ({url})"),
            format!("Open ({url})."),
            format!("{url}:"),
        ] {
            assert_eq!(
                targets(&text, &[])
                    .into_iter()
                    .map(|(_, t)| t)
                    .collect::<Vec<_>>(),
                vec![web(url)],
                "{text}"
            );
        }
    }
}

#[test]
fn web_link_in_inline_code_is_whole() {
    let text = "run `http://localhost:8080/игра/index.html` now";
    let start = text.find('`').unwrap_or(0) + 1;
    let end = text.rfind('`').unwrap_or(0);
    assert_eq!(
        targets(text, std::slice::from_ref(&(start..end))),
        vec![(
            "http://localhost:8080/игра/index.html".into(),
            web("http://localhost:8080/игра/index.html")
        )]
    );
}

#[test]
fn a_file_path_round_trips_through_its_url() {
    for path in [
        "/tmp/Тест папка/index.html",
        "/tmp/a (1)/b#c?d%e.html",
        "/tmp/it's [x]/{y}.html",
        "/tmp/chapter#L7",
        "/tmp/chapter:17",
    ] {
        let url = file_url(path);
        assert_eq!(file_target(&url).as_deref(), Some(path), "{url}");
    }
}

#[test]
fn markdown_path_detection_handles_supported_extensions() {
    for md in [
        "README.md",
        "/work/docs/guide.MD",
        "a/b.markdown",
        "p.mdx",
        "n.mkd",
    ] {
        assert!(is_markdown_path(md), "{md}");
    }
    for other in ["main.rs", "notes.txt", "md", "README.md.bak", "/dir/"] {
        assert!(!is_markdown_path(other), "{other}");
    }
}
