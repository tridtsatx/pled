use std::io::Read;

use flate2::read::ZlibDecoder;

use crate::dsl::parse_dsl;
use crate::error::OfficeError;

use super::render;

fn pdf_contains_unicode_hex(pdf: &[u8], ch: char) -> bool {
    let mut buf = [0u16; 2];
    let mut hex = String::from("<");
    for unit in ch.encode_utf16(&mut buf) {
        hex.push_str(&format!("{unit:04X}"));
    }
    hex.push('>');
    let hay = String::from_utf8_lossy(pdf);
    hay.contains(&hex) || hay.contains(&hex.to_ascii_lowercase())
}

fn count_pages(pdf: &[u8]) -> usize {
    let s = String::from_utf8_lossy(pdf);
    s.matches("/Type /Page\n").count() + s.matches("/Type/Page").count()
}

fn inflate_any_stream(pdf: &[u8]) -> Vec<Vec<u8>> {
    let mut streams = Vec::new();
    let marker = b"stream\n";
    let end_marker = b"\nendstream";
    let mut pos = 0;
    while let Some(rel) = pdf[pos..].windows(marker.len()).position(|w| w == marker) {
        let start = pos + rel + marker.len();
        let Some(end_rel) = pdf[start..]
            .windows(end_marker.len())
            .position(|w| w == end_marker)
        else {
            break;
        };
        let raw = &pdf[start..start + end_rel];
        let mut out = Vec::new();
        if ZlibDecoder::new(raw).read_to_end(&mut out).is_ok() && !out.is_empty() {
            streams.push(out);
        }
        pos = start + end_rel + end_marker.len();
    }
    streams
}

fn assert_common_pdf_invariants(pdf: &[u8], required_chars: &[char], min_pages: usize) {
    assert!(pdf.starts_with(b"%PDF-"), "missing PDF header");
    let text = String::from_utf8_lossy(pdf);
    assert!(text.contains("%%EOF"), "missing EOF trailer");
    assert!(text.contains("/Type0"), "missing Type0 font");
    assert!(text.contains("/CIDFontType2"), "missing CIDFontType2");
    assert!(text.contains("/Identity-H"), "missing Identity-H encoding");
    assert!(text.contains("/ToUnicode"), "missing ToUnicode CMap");
    assert!(text.contains("/FontFile2"), "missing embedded TTF stream");
    assert!(text.contains("/FlateDecode"), "missing FlateDecode stream");
    assert!(
        count_pages(pdf) >= min_pages,
        "expected >= {min_pages} pages, got {}",
        count_pages(pdf)
    );
    for &ch in required_chars {
        assert!(
            pdf_contains_unicode_hex(pdf, ch),
            "ToUnicode CMap missing mapping for {ch:?} (U+{:04X})",
            ch as u32
        );
    }
    let inflated = inflate_any_stream(pdf);
    assert!(
        inflated.iter().any(|s| {
            let txt = String::from_utf8_lossy(s);
            txt.contains("BT") && txt.contains("ET") && txt.contains("Tj")
        }),
        "expected at least one inflated text content stream"
    );
}

#[test]
fn renders_latin_and_cyrillic_document_with_pagination() {
    let mut paragraphs = String::new();
    for i in 0..38 {
        paragraphs.push_str(&format!(
            "<paragraph>Row {i}: Quarterly report — Квартальный отчёт и проверка переноса строк для PDF.</paragraph>"
        ));
    }
    let xml = format!(
        r#"<document style="gost">
            <header align="right">Q4 — {{page}} / {{pages}}</header>
            <toc title="Содержание" levels="2"/>
            <heading level="1">Отчёт 2026 / Report</heading>
            {paragraphs}
            <list type="bullet"><item>Latin item</item><item>Кириллица</item></list>
            <table><row><cell>Region</cell><cell>Выручка</cell></row><row><cell>EMEA</cell><cell>1.4M</cell></row></table>
            <quote author="Team">Reliable offline PDF export.</quote>
            <stat value="99.9%" label="Uptime"/>
        </document>"#
    );
    let parsed = parse_dsl(&xml).expect("parse document");
    let pdf = render(&parsed.doc).expect("render document pdf");
    assert_common_pdf_invariants(&pdf, &['Q', 'R', 'О', 'т', 'ч', 'ё', 'К', 'и', 'я'], 2);
}

#[test]
fn renders_latin_and_cyrillic_presentation_slides() {
    let xml = r#"
    <presentation theme="midnight" brand="Acme">
      <slide layout="title">
        <eyebrow>2026</eyebrow>
        <title>Roadmap / План развития</title>
        <subtitle>Быстрая сборка</subtitle>
        <notes>Speaker notes stay out of slide PDF.</notes>
      </slide>
      <slide layout="stats">
        <title>Метрики</title>
        <stat value="40%" label="Меньше задержка"/>
        <stat value="99.95%" label="Availability"/>
      </slide>
      <slide layout="content">
        <title>Summary</title>
        <bullets><item>Latin bullet</item><item>Русский пункт</item></bullets>
      </slide>
    </presentation>
    "#;
    let parsed = parse_dsl(xml).expect("parse presentation");
    let pdf = render(&parsed.doc).expect("render presentation pdf");
    assert_common_pdf_invariants(&pdf, &['R', 'П', 'л', 'а', 'н', 'М', 'р', 'й'], 3);
}

#[test]
fn renders_workbook_with_evaluated_formulas_and_cyrillic() {
    let xml = r#"
    <workbook title="Бюджет 2026">
      <worksheet name="Сводка" widths="24,16" freeze-rows="1">
        <row><cell bold="true">Статья</cell><cell bold="true">Сумма</cell></row>
        <row><cell>Hosting</cell><cell type="number">1250</cell></row>
        <row><cell>Storage</cell><cell type="number">750</cell></row>
        <row><cell bold="true">Итого</cell><cell type="formula" bold="true">=SUM(B2:B3)</cell></row>
      </worksheet>
    </workbook>
    "#;
    let parsed = parse_dsl(xml).expect("parse workbook");
    let pdf = render(&parsed.doc).expect("render workbook pdf");
    // Formula evaluates to 2000; digit '2' and '0' plus Cyrillic headers must appear in ToUnicode.
    assert_common_pdf_invariants(&pdf, &['Б', 'С', 'И', 'т', 'г', 'о', 'H', '2', '0'], 1);
}

#[test]
fn rejects_unsupported_browser_nodes_in_pdf() {
    let parsed = parse_dsl("<document><formula>x^2</formula></document>").expect("parse");
    assert!(matches!(
        render(&parsed.doc),
        Err(OfficeError::UnsupportedNode(_))
    ));
}
