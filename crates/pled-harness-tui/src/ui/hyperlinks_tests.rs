use ratatui::style::Style;

use super::*;

fn draw(text: &str) -> Buffer {
    let mut buf = Buffer::empty(Rect::new(0, 0, 60, 1));
    buf.set_string(0, 0, text, Style::default());
    let area = buf.area;
    apply(&mut buf, area, Path::new("/work"));
    buf
}

#[test]
fn a_pled_link_becomes_one_osc8_cell_over_the_word() {
    let buf = draw("see pled://file/out/report.md.");
    assert_eq!(buf[(0, 0)].symbol(), "s");
    let word = "pled://file/out/report.md";
    assert_eq!(
        buf[(4, 0)].symbol(),
        format!("\x1b]8;;file:///work/out/report.md\x1b\\{word}\x1b]8;;\x1b\\")
    );
    assert_eq!(
        buf[(4, 0)].diff_option,
        CellDiffOption::ForcedWidth(NonZeroU16::new(word.len() as u16).expect("width"))
    );
    for x in 5..4 + word.len() as u16 {
        assert_eq!(buf[(x, 0)].diff_option, CellDiffOption::Skip, "{x}");
    }
    // The full stop after the link is drawn as usual.
    assert_eq!(buf[(4 + word.len() as u16, 0)].symbol(), ".");
    assert_eq!(
        buf[(4 + word.len() as u16, 0)].diff_option,
        CellDiffOption::None
    );
}

#[test]
fn paths_resolve_and_prose_stays() {
    let cwd = Path::new("/work");
    assert_eq!(
        link_url("/etc/hosts", cwd).as_deref(),
        Some("file:///etc/hosts")
    );
    assert_eq!(
        link_url("src/main.rs:12", cwd).as_deref(),
        Some("file:///work/src/main.rs")
    );
    assert_eq!(
        link_url("./run.sh", cwd).as_deref(),
        Some("file:///work/run.sh")
    );
    for word in [
        "and/or",
        "https://x.dev/a.html",
        "--x/y.rs",
        "word",
        "*.rs/x.y",
        "//c",
    ] {
        assert_eq!(link_url(word, cwd), None, "{word}");
    }
    let buf = draw("plain words, nothing/here");
    assert!((0..25).all(|x| buf[(x, 0)].diff_option == CellDiffOption::None));
}
