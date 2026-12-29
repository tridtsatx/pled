use super::*;
use pled_harness_render::syntax::TokenKind;

#[test]
fn lex_code_lines_preserves_crlf_trim_and_multiline_state() {
    let sample = "/* block\r\ncomment */\r\nfn answer() -> u32 {\r\n    42\r\n}\r\n";
    let lines = lex_code_lines(sample, Some(Lang::Rust), None, 10);

    assert_eq!(lines.len(), 5);
    assert_eq!(lines[0].line_number, 10);
    assert_eq!(lines[0].text, "/* block");
    assert_eq!(lines[1].text, "comment */");
    assert_eq!(lines[4].line_number, 14);

    assert!(
        lines[1]
            .tokens
            .iter()
            .any(|t| t.kind == Some(TokenKind::Comment))
    );
    assert!(
        lines[2]
            .tokens
            .iter()
            .any(|t| t.kind == Some(TokenKind::Keyword) && &lines[2].text[t.range.clone()] == "fn")
    );
    assert!(
        lines[3]
            .tokens
            .iter()
            .any(|t| t.kind == Some(TokenKind::Number) && &lines[3].text[t.range.clone()] == "42")
    );
}

#[test]
fn lex_code_lines_handles_empty_input_and_unknown_language() {
    let empty = lex_code_lines("", None, Some("plain.txt"), 1);
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0].text, "");
    assert!(empty[0].tokens.is_empty());

    let plain = lex_code_lines("hello world", None, Some("notes.txt"), 5);
    assert_eq!(plain.len(), 1);
    assert_eq!(plain[0].line_number, 5);
    assert!(plain[0].tokens.is_empty());
}

#[test]
fn line_syntax_highlights_produce_sorted_non_overlapping_ranges() {
    let theme = Theme::dark();
    let sample = "let total = 123;";
    let lines = lex_code_lines(sample, Some(Lang::Rust), None, 1);
    let hl = line_syntax_highlights(lines[0].text.len(), &lines[0].tokens, &theme);

    assert!(!hl.is_empty());
    let mut prev_end = 0;
    for (range, style) in &hl {
        assert!(range.start >= prev_end);
        assert!(range.start < range.end);
        assert!(range.end <= lines[0].text.len());
        assert!(style.color.is_some());
        prev_end = range.end;
    }

    assert_eq!(hl[0].1.color, Some(theme.syntax_color(TokenKind::Keyword)));
}

fn has_token(line: &LexedLine<'_>, kind: TokenKind, text: &str) -> bool {
    line.tokens
        .iter()
        .any(|t| t.kind == Some(kind) && &line.text[t.range.clone()] == text)
}

#[test]
fn html_script_and_style_bodies_are_highlighted_as_javascript_and_css() {
    let html =
        "<style>\n  a { color: #fff; }\n</style>\n<script>\n  const n = 42; // c\n</script>\n";
    let lines = lex_code_lines(html, None, Some("page.html"), 1);

    assert!(has_token(&lines[1], TokenKind::Function, "color"));
    assert!(has_token(&lines[1], TokenKind::Number, "#fff"));
    assert!(has_token(&lines[4], TokenKind::Keyword, "const"));
    assert!(has_token(&lines[4], TokenKind::Number, "42"));
    assert!(has_token(&lines[4], TokenKind::Comment, "// c"));
}

#[test]
fn html_slice_from_inside_a_script_or_style_body_is_highlighted() {
    // A file page, edit or hunk that starts after the opening tag.
    let script = lex_code_lines("  let a = 1;\n</script>\n", None, Some("a.html"), 1);
    assert!(has_token(&script[0], TokenKind::Keyword, "let"));

    let style = lex_code_lines("a { color: red; }\n</style>", None, Some("a.vue"), 1);
    assert!(has_token(&style[0], TokenKind::Function, "color"));

    // A slice with no tag at all is sniffed.
    let bare = lex_code_lines("function f() {\n  return 1;\n}", None, Some("a.html"), 1);
    assert!(has_token(&bare[0], TokenKind::Keyword, "function"));
}

#[gpui::test]
fn wrap_lines_wraps_within_narrow_container_while_default_scrolls_sideways(
    cx: &mut gpui::TestAppContext,
) {
    use crate::theme::ThemeMode;
    use std::cell::RefCell;
    use std::rc::Rc;

    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));
    let long_line = "Waiting refused: background work is still running. Do NOT sleep or poll for it; wait for the completion message to arrive automatically before continuing this task.";
    let row_h = cx.update(|cx| cx.theme().components.code_block.row_height);

    struct ProbeHost {
        wrap: bool,
        text: String,
        x_scroll: ScrollHandle,
        container_bounds: Rc<RefCell<Bounds<Pixels>>>,
        block_bounds: Rc<RefCell<Bounds<Pixels>>>,
    }

    impl Render for ProbeHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let cb = self.container_bounds.clone();
            let bb = self.block_bounds.clone();
            div()
                .relative()
                .w(px(280.0))
                .flex()
                .flex_col()
                .child(
                    canvas(
                        move |bounds, _, _| *cb.borrow_mut() = bounds,
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    div()
                        .relative()
                        .w_full()
                        .min_w_0()
                        .child(
                            canvas(
                                move |bounds, _, _| *bb.borrow_mut() = bounds,
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                        .child(
                            CodeBlock::new("wrap-test", self.text.clone())
                                .title("Output")
                                .show_header(false)
                                .wrap_lines(self.wrap)
                                .x_scroll_probe(self.x_scroll.clone()),
                        ),
                )
        }
    }

    // Wrapped mode: fits horizontally and spans multiple lines vertically.
    let cb_w = Rc::new(RefCell::new(Bounds::default()));
    let bb_w = Rc::new(RefCell::new(Bounds::default()));
    let x_w = ScrollHandle::new();
    let win_w = cx.add_window({
        let cb = cb_w.clone();
        let bb = bb_w.clone();
        let x = x_w.clone();
        move |_, _| ProbeHost {
            wrap: true,
            text: long_line.to_owned(),
            x_scroll: x,
            container_bounds: cb,
            block_bounds: bb,
        }
    });
    cx.update_window(win_w.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let cb_w = *cb_w.borrow();
    let bb_w = *bb_w.borrow();
    assert!(
        bb_w.right() <= cb_w.right() + px(0.5),
        "wrapped CodeBlock overflowed container: block={bb_w:?} container={cb_w:?}"
    );
    assert!(
        bb_w.size.height > row_h * 2.0,
        "wrapped CodeBlock did not wrap onto multiple lines: height={:?} row_h={row_h:?}",
        bb_w.size.height
    );

    // Default (unwrapped) mode: still scrolls horizontally while staying bounded.
    let cb_s = Rc::new(RefCell::new(Bounds::default()));
    let bb_s = Rc::new(RefCell::new(Bounds::default()));
    let x_s = ScrollHandle::new();
    let win_s = cx.add_window({
        let cb = cb_s.clone();
        let bb = bb_s.clone();
        let x = x_s.clone();
        move |_, _| ProbeHost {
            wrap: false,
            text: long_line.to_owned(),
            x_scroll: x,
            container_bounds: cb,
            block_bounds: bb,
        }
    });
    cx.update_window(win_s.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let cb_s = *cb_s.borrow();
    let bb_s = *bb_s.borrow();
    assert!(
        bb_s.right() <= cb_s.right() + px(0.5),
        "unwrapped CodeBlock overflowed container: block={bb_s:?} container={cb_s:?}"
    );
    assert!(
        x_s.max_offset().x > px(100.0),
        "unwrapped CodeBlock should scroll sideways: {:?}",
        x_s.max_offset()
    );
}
