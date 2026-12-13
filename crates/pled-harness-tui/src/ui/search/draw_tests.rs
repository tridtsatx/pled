//! The overlay against the approved mockup: `mockSearch` ported cell for cell
//! (its `put`/`seq`/`rput`/`divider` calls and colour tokens), then compared
//! with what `draw` paints at 120×23 for the query `theme`.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};

use pled_harness_render::{ColorMode, RenderOptions, Theme};

use super::*;
use crate::ui::search::{Hit, SearchState, Target};

const W: u16 = 120;
const H: u16 = 23;

fn opts() -> RenderOptions {
    // Pinned: COLORTERM / NO_COLOR in the environment must not change the
    // colours this test reads.
    RenderOptions::with_theme_color(W, false, Theme::truecolor(), ColorMode::Truecolor)
}

fn mock_hit(target: Target, label: &str, extra: &str, desc: &str) -> Hit {
    let at = label.to_lowercase().find("theme");
    Hit {
        target,
        label: label.to_string(),
        extra: (extra == "current").then_some("current"),
        desc: desc.to_string(),
        head: label.to_string(),
        detail: String::new(),
        highlights: at.map_or_else(Vec::new, |at| (at..at + 5).collect()),
        skip: 0,
    }
}

/// The eleven rows of `mockSearch`, in its order.
fn mockup_hits() -> Vec<Hit> {
    let mut first = mock_hit(
        Target::Command {
            name: "theme".into(),
            insert: false,
        },
        "/theme",
        "",
        "Pick a colour theme, previews live",
    );
    first.detail = "opens the theme picker; arrows preview themes live, esc reverts".into();
    vec![
        first,
        mock_hit(
            Target::Setting("theme.name"),
            "Theme",
            "",
            "Appearance › Theme · graphite",
        ),
        mock_hit(
            Target::Setting("theme.follow_terminal"),
            "Theme follows terminal bg",
            "",
            "Appearance › Theme · off",
        ),
        mock_hit(
            Target::Theme("graphite".into()),
            "graphite",
            "current",
            "neutral dark, amber accent",
        ),
        mock_hit(
            Target::Theme("titanium".into()),
            "titanium",
            "",
            "cool dark, blue accent",
        ),
        mock_hit(Target::Theme("gruvbox-dark".into()), "gruvbox-dark", "", ""),
        mock_hit(Target::Theme("pled-light".into()), "pled-light", "", ""),
        mock_hit(
            Target::Session("s1".into()),
            "swampy theme cleanup",
            "",
            "codeapp · 2h ago · 41 messages",
        ),
        mock_hit(
            Target::File("crates/pled-harness-render/src/theme.rs".into()),
            "crates/pled-harness-render/src/theme.rs",
            "",
            "",
        ),
        mock_hit(
            Target::File("crates/pled-harness-render/src/theme_derive.rs".into()),
            "crates/pled-harness-render/src/theme_derive.rs",
            "",
            "",
        ),
        mock_hit(
            Target::Key("theme_picker"),
            "Open theme picker",
            "",
            "unbound",
        ),
    ]
}

// ─── the mockup's grid, ported ──────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
struct MockCell {
    ch: char,
    fg: &'static str,
    bg: &'static str,
    b: bool,
    u: bool,
}

#[derive(Clone, Copy, Default)]
struct St {
    fg: Option<&'static str>,
    bg: Option<&'static str>,
    b: bool,
    u: bool,
}

fn fg(t: &'static str) -> St {
    St {
        fg: Some(t),
        ..St::default()
    }
}

struct Grid {
    c: Vec<Vec<MockCell>>,
}

impl Grid {
    fn new() -> Self {
        let blank = MockCell {
            ch: ' ',
            fg: "fg",
            bg: "bg",
            b: false,
            u: false,
        };
        Self {
            c: vec![vec![blank; W as usize]; H as usize],
        }
    }

    fn put(&mut self, x: usize, y: usize, s: &str, st: St) -> usize {
        for (i, ch) in s.chars().enumerate() {
            let c = &mut self.c[y][x + i];
            c.ch = ch;
            if let Some(f) = st.fg {
                c.fg = f;
            }
            if let Some(b) = st.bg {
                c.bg = b;
            }
            c.b = st.b;
            c.u = st.u;
        }
        x + s.chars().count()
    }

    fn rput(&mut self, xe: usize, y: usize, s: &str, st: St) {
        self.put(xe - s.chars().count(), y, s, st);
    }

    fn bg(&mut self, x: usize, y: usize, w: usize, bg: &'static str) {
        for cell in &mut self.c[y][x..x + w] {
            cell.bg = bg;
        }
    }

    fn mock_box(&mut self, x: usize, y: usize, w: usize, h: usize) {
        for row in &mut self.c[y..y + h] {
            for c in &mut row[x..x + w] {
                *c = MockCell {
                    ch: ' ',
                    fg: "fg",
                    bg: "panel",
                    b: false,
                    u: false,
                };
            }
        }
        let st = fg("border");
        self.put(x, y, &format!("╭{}╮", "─".repeat(w - 2)), st);
        for yy in y + 1..y + h - 1 {
            self.put(x, yy, "│", st);
            self.put(x + w - 1, yy, "│", st);
        }
        self.put(x, y + h - 1, &format!("╰{}╯", "─".repeat(w - 2)), st);
        let xx = self.put(x + 2, y, " ", st);
        let xx = self.put(
            xx,
            y,
            "Search",
            St {
                fg: Some("bold"),
                b: true,
                ..St::default()
            },
        );
        self.put(xx, y, " ", st);
        let n = "shift shift".len();
        let xx = self.put(x + w - 4 - n, y, " ", st);
        let xx = self.put(xx, y, "shift shift", fg("faint"));
        self.put(xx, y, " ", st);
    }

    fn divider(&mut self, x: usize, y: usize, w: usize) {
        self.put(x, y, &format!("├{}┤", "─".repeat(w - 2)), fg("border"));
    }
}

/// `mockSearch()` for its own rows, minus the transcript ghost behind the box.
fn mock_search(hits: &[Hit]) -> Grid {
    let mut g = Grid::new();
    let (bx, bw, by) = (14usize, 92usize, 1usize);
    let (x0, xe) = (bx + 2, bx + bw - 2);
    let bh = 4 + hits.len() + 4;
    g.mock_box(bx, by, bw, bh);
    let x = g.put(x0, by + 1, "❯ ", fg("accent"));
    let x = g.put(x, by + 1, "theme", fg("bold"));
    g.put(
        x,
        by + 1,
        " ",
        St {
            bg: Some("fg"),
            ..St::default()
        },
    );
    g.rput(xe, by + 1, &format!("{} results", hits.len()), fg("faint"));
    let mut x = g.put(
        x0,
        by + 2,
        " all ",
        St {
            fg: Some("onaccent"),
            bg: Some("accent"),
            b: true,
            ..St::default()
        },
    );
    for (n, c) in [
        ("commands", 1),
        ("settings", 2),
        ("themes", 4),
        ("sessions", 1),
        ("files", 2),
        ("keys", 1),
    ] {
        x = g.put(x, by + 2, &format!("  {n}"), fg("dim"));
        x = g.put(x, by + 2, &format!(" {c}"), fg("faint"));
    }
    g.divider(bx, by + 3, bw);
    for (i, hit) in hits.iter().enumerate() {
        let yy = by + 4 + i;
        let sel = i == 0;
        let bg = sel.then_some("sel");
        let with = |t: &'static str| St {
            fg: Some(t),
            bg,
            ..St::default()
        };
        if sel {
            g.bg(bx + 1, yy, bw - 2, "sel");
        }
        let cat = hit.target.category();
        let mut xx = g.put(x0, yy, if sel { "❯ " } else { "  " }, with("accent"));
        let tone = match cat {
            Category::Command => "violet",
            Category::Setting => "cyan",
            Category::Theme => "accent",
            Category::Session => "green",
            Category::File => "dim",
            Category::Key => "yellow",
            Category::Model | Category::Menu => unreachable!("not in the mockup"),
        };
        xx = g.put(xx, yy, &format!("{} ", cat.icon(false)), with(tone));
        for (k, ch) in hit.label.chars().enumerate() {
            let st = if hit.highlights.contains(&k) {
                St {
                    fg: Some("accent"),
                    bg,
                    b: true,
                    u: true,
                }
            } else {
                with(if sel { "bold" } else { "fg" })
            };
            g.put(xx + k, yy, &ch.to_string(), st);
        }
        xx += hit.label.chars().count();
        if let Some(extra) = hit.extra {
            g.put(xx + 2, yy, extra, with("green"));
        }
        if !hit.desc.is_empty() {
            g.put(x0 + 46, yy, &hit.desc, with("dim"));
        }
        g.rput(xe, yy, cat.name(), with("faint"));
    }
    let sy = by + 4 + hits.len() + 1;
    g.divider(bx, sy - 1, bw);
    let x = g.put(x0, sy, "/theme", fg("accent"));
    g.put(
        x,
        sy,
        "  opens the theme picker; arrows preview themes live, esc reverts",
        fg("dim"),
    );
    g.put(
        x0,
        sy + 1,
        "↑↓ move   enter open   tab category   ctrl+u clear   esc close",
        fg("faint"),
    );
    g
}

/// A mockup colour token as the theme paints it.
fn token(t: &str, theme: &Theme) -> Option<Color> {
    match t {
        "fg" => theme.fg.fg,
        "bold" => theme.bold.fg,
        "dim" => theme.dim.fg,
        "faint" => theme.faint.fg,
        "accent" => theme.accent.fg,
        "green" => theme.green.fg,
        "cyan" => theme.cyan.fg,
        "violet" => theme.violet.fg,
        "yellow" => theme.yellow.fg,
        "border" => theme.border.fg,
        "panel" => theme.panel.bg,
        "sel" => theme.selected_bg.bg,
        "onaccent" => theme.on_accent.fg,
        other => panic!("unknown token {other}"),
    }
}

fn render(search: &SearchState) -> (Buffer, Rect) {
    let opts = opts();
    let mut terminal = Terminal::new(TestBackend::new(W, H)).expect("terminal");
    let mut drawn = Rect::default();
    terminal
        .draw(|f| {
            drawn = area(f.area(), search.visible_len());
            draw(f, drawn, search, &opts);
        })
        .expect("draw");
    (terminal.backend().buffer().clone(), drawn)
}

fn text_rows(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

#[test]
fn the_box_sits_where_the_mockup_puts_it() {
    let screen = Rect::new(0, 0, W, H);
    assert_eq!(area(screen, 11), Rect::new(14, 1, 92, 19));
    // Shorter lists shorten it from below; the query row never moves.
    assert_eq!(area(screen, 2), Rect::new(14, 1, 92, 10));
    // More rows than fit: capped one row short of the bottom.
    assert_eq!(area(screen, 99), Rect::new(14, 1, 92, 21));
    assert_eq!(list_capacity(H), 13);
}

#[test]
fn the_overlay_matches_the_mockup_cell_for_cell() {
    let hits = mockup_hits();
    let search = SearchState::with_hits("theme", hits.clone());
    let (buf, drawn) = render(&search);
    let mock = mock_search(&hits);
    let theme = opts().theme;
    let (cursor_x, cursor_y) = (16 + 7, 2);
    for y in drawn.top()..drawn.bottom() {
        for x in drawn.left()..drawn.right() {
            let want = mock.c[y as usize][x as usize];
            let got = &buf[(x, y)];
            let at = format!("cell ({x},{y}) {want:?} vs {got:?}");
            assert_eq!(got.symbol(), want.ch.to_string(), "{at}");
            // The mockup's block cursor is the terminal cursor here.
            if (x, y) != (cursor_x, cursor_y) {
                assert_eq!(Some(got.bg), token(want.bg, &theme), "bg {at}");
            }
            if want.ch != ' ' {
                assert_eq!(Some(got.fg), token(want.fg, &theme), "fg {at}");
                assert_eq!(got.modifier.contains(Modifier::BOLD), want.b, "bold {at}");
                assert_eq!(
                    got.modifier.contains(Modifier::UNDERLINED),
                    want.u,
                    "underline {at}"
                );
            }
        }
    }
    // The dump in the task report comes from here (`--nocapture`).
    println!("{}", text_rows(&buf).join("\n"));
}

#[test]
fn a_selected_category_chip_is_highlighted_and_nothing_moves() {
    let mut search = SearchState::with_hits("theme", mockup_hits());
    let (before, _) = render(&search);
    search.cycle_category(1);
    search.cycle_category(1);
    assert_eq!(search.category(), Some(Category::Setting));
    let (after, _) = render(&search);
    let rows = |b: &Buffer| text_rows(b)[3].clone();
    assert_eq!(rows(&before), rows(&after), "chip text must not shift");
    let theme = opts().theme;
    // ` settings 2 ` is on accent: x0 + 17 (pad) .. the pad after the count.
    let x0 = 16;
    assert_eq!(Some(after[(x0 + 17, 3)].bg), theme.panel.bg);
    for x in x0 + 18..x0 + 30 {
        assert_eq!(Some(after[(x, 3)].bg), theme.accent.fg, "x={x}");
    }
    assert_eq!(
        Some(after[(x0, 3)].bg),
        theme.panel.bg,
        "`all` lost the accent"
    );
    // Only the two settings rows are listed, and the count follows.
    assert_eq!(search.visible_len(), 2);
    assert!(text_rows(&after)[2].ends_with("2 results │"));
}

#[test]
fn an_empty_list_says_so_and_the_box_keeps_its_chrome() {
    let search = SearchState::with_hits("zzz", Vec::new());
    let (buf, drawn) = render(&search);
    assert_eq!(drawn.height, 9);
    let rows = text_rows(&buf);
    assert!(rows[5].contains("no matches"), "{rows:#?}");
    assert!(rows[2].ends_with("0 results │"), "{rows:#?}");
    assert!(rows[8].contains("esc close"), "{rows:#?}");
}

#[test]
fn ascii_only_swaps_every_glyph() {
    let opts = RenderOptions::with_theme_color(W, true, Theme::truecolor(), ColorMode::Truecolor);
    let search = SearchState::with_hits("theme", mockup_hits());
    let mut terminal = Terminal::new(TestBackend::new(W, H)).expect("terminal");
    terminal
        .draw(|f| draw(f, area(f.area(), search.visible_len()), &search, &opts))
        .expect("draw");
    let rows = text_rows(terminal.backend().buffer());
    let text = rows.join("\n");
    for glyph in ["╭", "├", "❯", "⌘", "⚙", "◐", "◷", "▤", "⌨", "↑"] {
        assert!(!text.contains(glyph), "{glyph} in\n{text}");
    }
    assert!(rows[5].contains("> / /theme"), "{rows:#?}");
}

#[test]
fn a_cut_label_never_marks_its_ellipsis() {
    let opts = RenderOptions::with_theme_color(50, false, Theme::truecolor(), ColorMode::Truecolor);
    let label = "crates/pled-harness-render/src/a_very_long_theme_module.rs";
    let mut hit = mock_hit(Target::File(label.into()), label, "", "");
    // Every letter matched — the ones the cut hides included.
    hit.highlights = (0..label.len()).collect();
    let search = SearchState::with_hits("theme", vec![hit]);
    let mut terminal = Terminal::new(TestBackend::new(50, H)).expect("terminal");
    terminal
        .draw(|f| draw(f, area(f.area(), search.visible_len()), &search, &opts))
        .expect("draw");
    let buf = terminal.backend().buffer();
    let (x, y) = (0..buf.area.height)
        .flat_map(|y| (0..buf.area.width).map(move |x| (x, y)))
        .find(|&(x, y)| buf[(x, y)].symbol() == "…")
        .expect("the label is cut");
    let underlined = |x: u16| buf[(x, y)].modifier.contains(Modifier::UNDERLINED);
    assert!(!underlined(x), "the ellipsis is marked");
    assert!(underlined(x - 1), "the last kept letter is not");
}

#[test]
fn a_narrow_screen_drops_the_description_column() {
    let opts = RenderOptions::with_theme_color(50, false, Theme::truecolor(), ColorMode::Truecolor);
    let search = SearchState::with_hits("theme", mockup_hits());
    let mut terminal = Terminal::new(TestBackend::new(50, H)).expect("terminal");
    terminal
        .draw(|f| draw(f, area(f.area(), search.visible_len()), &search, &opts))
        .expect("draw");
    let rows = text_rows(terminal.backend().buffer());
    assert!(!rows.join("\n").contains("Pick a colour"), "{rows:#?}");
    // Long labels end in an ellipsis before the category column.
    assert!(
        rows.iter()
            .any(|r| r.contains('…') && r.trim_end().ends_with("file │")),
        "{rows:#?}"
    );
}
