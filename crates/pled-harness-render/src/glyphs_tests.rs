use super::*;

/// `ascii_only` means every glyph is plain ASCII, the new ones included.
#[test]
fn the_ascii_table_is_ascii() {
    let g = Glyphs::new(true);
    for glyph in [
        g.bar_full,
        g.bar_empty,
        g.running,
        g.pointer,
        g.ok,
        g.tool_ok,
        g.fail,
        g.warn,
        g.main_dot,
        g.agent_dot,
        g.tool,
        g.prompt,
        g.plan_active,
        g.plan_pending,
        g.dot_sep,
        g.ellipsis,
        g.vline,
        g.vcorner,
        g.hline,
        g.chevrons,
        g.disabled,
        g.stopped,
    ] {
        assert!(glyph.is_ascii(), "{glyph:?}");
    }
}
