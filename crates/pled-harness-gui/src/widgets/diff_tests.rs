use super::*;
use pled_harness_render::syntax::TokenKind;

#[test]
fn from_texts_computes_stats_folding_and_syntax_tokens() {
    let old = "\
line 1
line 2
line 3
line 4
line 5
fn old_fn() -> i32 { 1 }
line 7
line 8
line 9
line 10
line 11
";
    let new = "\
line 1
line 2
line 3
line 4
line 5
fn new_fn() -> i32 { 2 }
line 7
line 8
line 9
line 10
line 11
";

    let doc = DiffDocument::from_texts_with_context(old, new, Some(Lang::Rust), None, 2);
    assert_eq!(doc.stats.additions, 1);
    assert_eq!(doc.stats.deletions, 1);
    assert_eq!(doc.max_line_number, 11);

    assert_eq!(doc.blocks.len(), 3);
    match &doc.blocks[0] {
        DiffBlock::Collapsed { rows, .. } => assert_eq!(rows.len(), 3),
        DiffBlock::Rows(_) => panic!("expected collapsed leading context"),
    }
    match &doc.blocks[1] {
        DiffBlock::Rows(rows) => {
            assert_eq!(rows.len(), 6);
            assert_eq!(rows[2].kind, DiffRowKind::Remove);
            assert_eq!(rows[3].kind, DiffRowKind::Add);
            assert!(
                rows[2]
                    .tokens
                    .iter()
                    .any(|t| t.kind == Some(TokenKind::Keyword))
            );
            assert!(!rows[2].word_marks.is_empty());
            assert!(!rows[3].word_marks.is_empty());
        }
        DiffBlock::Collapsed { .. } => panic!("expected visible diff block"),
    }
    match &doc.blocks[2] {
        DiffBlock::Collapsed { rows, .. } => assert_eq!(rows.len(), 3),
        DiffBlock::Rows(_) => panic!("expected collapsed trailing context"),
    }
}

#[test]
fn compute_word_marks_identifies_multiple_changed_words_and_unicode_safely() {
    let old = "let α = old_value(first);";
    let new = "let β = new_value(first);";
    let (old_marks, new_marks) = compute_word_marks(old, new);

    let old_marked: Vec<&str> = old_marks.iter().map(|r| &old[r.clone()]).collect();
    let new_marked: Vec<&str> = new_marks.iter().map(|r| &new[r.clone()]).collect();
    assert_eq!(old_marked, vec!["α", "old_value"]);
    assert_eq!(new_marked, vec!["β", "new_value"]);

    for r in &old_marks {
        assert!(old.is_char_boundary(r.start));
        assert!(old.is_char_boundary(r.end));
    }
    for r in &new_marks {
        assert!(new.is_char_boundary(r.start));
        assert!(new.is_char_boundary(r.end));
    }
}

#[test]
fn compute_word_marks_suppresses_noise_when_lines_have_no_common_tokens() {
    let (old_marks, new_marks) = compute_word_marks("totally different", "nothing shared");
    assert!(old_marks.is_empty());
    assert!(new_marks.is_empty());
}

#[test]
fn pair_rows_for_split_aligns_unbalanced_deletes_and_adds() {
    let doc = DiffDocument::from_texts_with_context(
        "keep\na\nb\nc\ntail\n",
        "keep\nx\ntail\n",
        None,
        None,
        3,
    );
    let DiffBlock::Rows(rows) = &doc.blocks[0] else {
        panic!("expected single visible block");
    };
    let pairs = pair_rows_for_split(rows);

    assert_eq!(pairs.len(), 5);
    assert_eq!(pairs[0].left.unwrap().text, "keep");
    assert_eq!(pairs[0].right.unwrap().text, "keep");

    assert_eq!(pairs[1].left.unwrap().text, "a");
    assert_eq!(pairs[1].right.unwrap().text, "x");

    assert_eq!(pairs[2].left.unwrap().text, "b");
    assert!(pairs[2].right.is_none());

    assert_eq!(pairs[3].left.unwrap().text, "c");
    assert!(pairs[3].right.is_none());

    assert_eq!(pairs[4].left.unwrap().text, "tail");
    assert_eq!(pairs[4].right.unwrap().text, "tail");
}

#[test]
fn from_unified_parses_headers_line_numbers_and_word_marks() {
    let patch = "\
@@ -10,3 +10,3 @@ fn example()
 fn example() {
-    let x = 1;
+    let x = 2;
 }
";
    let doc = DiffDocument::from_unified(patch, Some(Lang::Rust), None);
    assert_eq!(doc.stats.deletions, 1);
    assert_eq!(doc.stats.additions, 1);
    assert_eq!(doc.max_line_number, 12);

    let DiffBlock::Rows(rows) = &doc.blocks[0] else {
        panic!("expected rows");
    };
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].old_line, Some(10));
    assert_eq!(rows[0].new_line, Some(10));
    assert_eq!(rows[1].old_line, Some(11));
    assert_eq!(rows[1].new_line, None);
    assert_eq!(rows[2].old_line, None);
    assert_eq!(rows[2].new_line, Some(11));
    assert_eq!(rows[1].word_marks.len(), 1);
    assert_eq!(&rows[1].text[rows[1].word_marks[0].clone()], "1");
    assert_eq!(&rows[2].text[rows[2].word_marks[0].clone()], "2");
}

#[test]
fn html_hunk_inside_a_script_body_is_highlighted() {
    let patch = "@@ -10,3 +10,3 @@\n   const a = 1;\n-  let b = 2;\n+  let b = 3;\n   f(a, b);\n";
    let doc = DiffDocument::from_unified(patch, None, Some("index.html"));
    let rows: Vec<&DiffRow> = doc
        .blocks
        .iter()
        .flat_map(|block| match block {
            DiffBlock::Rows(rows) | DiffBlock::Collapsed { rows, .. } => rows.iter(),
        })
        .collect();
    assert!(rows.len() >= 4);
    for row in rows.iter().filter(|r| r.text.contains("const")) {
        assert!(
            row.tokens
                .iter()
                .any(|t| t.kind == Some(TokenKind::Keyword))
        );
    }
    let added = rows.iter().find(|r| r.kind == DiffRowKind::Add);
    assert!(added.is_some_and(|r| r.tokens.iter().any(|t| t.kind == Some(TokenKind::Number))));
}
