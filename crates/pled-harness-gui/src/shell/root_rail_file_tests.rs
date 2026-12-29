use super::resolve_markdown_file_link;

#[test]
fn resolves_relative_parent_and_line_links_against_doc_dir() {
    let doc = "/work/docs/guide/intro.md";
    assert_eq!(
        resolve_markdown_file_link(doc, "next.md").as_deref(),
        Some("/work/docs/guide/next.md")
    );
    assert_eq!(
        resolve_markdown_file_link(doc, "./sub/page.md#overview").as_deref(),
        Some("/work/docs/guide/sub/page.md")
    );
    assert_eq!(
        resolve_markdown_file_link(doc, "../src/lib.rs#L42").as_deref(),
        Some("/work/docs/src/lib.rs#L42")
    );
    assert_eq!(
        resolve_markdown_file_link(r"C:\repo\docs\README.md", r"..\src\main.rs#L7").as_deref(),
        Some(r"C:\repo\src\main.rs#L7")
    );
}

#[test]
fn ignores_anchors_and_passes_through_urls_and_absolute_paths() {
    let doc = "/work/docs/README.md";
    assert_eq!(resolve_markdown_file_link(doc, ""), None);
    assert_eq!(resolve_markdown_file_link(doc, "  #heading"), None);
    assert_eq!(
        resolve_markdown_file_link(doc, "https://example.com/a").as_deref(),
        Some("https://example.com/a")
    );
    assert_eq!(
        resolve_markdown_file_link(doc, "mailto:hi@example.com").as_deref(),
        Some("mailto:hi@example.com")
    );
    assert_eq!(
        resolve_markdown_file_link(doc, "pled://file/src/main.rs").as_deref(),
        Some("pled://file/src/main.rs")
    );
    assert_eq!(
        resolve_markdown_file_link(doc, "file:///tmp/a.md").as_deref(),
        Some("file:///tmp/a.md")
    );
    assert_eq!(
        resolve_markdown_file_link(doc, "~/notes.md").as_deref(),
        Some("~/notes.md")
    );
    assert_eq!(
        resolve_markdown_file_link(doc, "/etc/hosts").as_deref(),
        Some("/etc/hosts")
    );
}
