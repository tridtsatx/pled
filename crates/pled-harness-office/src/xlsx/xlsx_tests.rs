use std::io::{Cursor, Read};

use calamine::{Reader, Xlsx};

use crate::dsl::parse_dsl;

use super::render;

fn part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

#[test]
fn writes_typed_cells_merges_formulas_with_cache_and_full_calc_on_load() {
    let xml = r##"
    <workbook title="Budget" date-system="1904">
      <worksheet name="Budget" widths="24,18" freeze-rows="1" freeze-columns="1">
        <row height="28"><cell bold="true" colspan="2">Budget Header</cell><cell/></row>
        <row><cell bold="true">Item</cell><cell bold="true">Amount</cell></row>
        <row><cell>Hosting</cell><cell type="number" format="#,##0.00">12.50</cell></row>
        <row><cell>=literal, not formula</cell><cell type="formula">=SUM(B3:B3)</cell></row>
        <row><cell type="boolean">true</cell><cell type="date">2026-11-02</cell></row>
        <row><cell type="formula">=1/0</cell><cell type="formula">=IF(B3&gt;10,"ok","no")</cell></row>
      </worksheet>
    </workbook>
    "##;
    let parsed = parse_dsl(xml).expect("parse workbook");
    let bytes = render(&parsed.doc).expect("render xlsx");

    let wb_xml = part(&bytes, "xl/workbook.xml");
    assert!(wb_xml.contains("date1904=\"1\""));
    assert!(wb_xml.contains("fullCalcOnLoad=\"1\""));
    assert!(wb_xml.contains("forceFullCalc=\"1\""));

    let sheet_xml = part(&bytes, "xl/worksheets/sheet1.xml");
    assert!(sheet_xml.contains("<mergeCell ref=\"A1:B1\"/>"));
    assert!(sheet_xml.contains("xSplit=\"1\" ySplit=\"1\""));
    assert!(sheet_xml.contains("<is><t xml:space=\"preserve\">=literal, not formula</t></is>"));
    assert!(
        sheet_xml.contains("<f>SUM(B3:B3)</f><v>12.5</v></c>"),
        "{sheet_xml}"
    );
    assert!(
        sheet_xml.contains("t=\"e\"><f>1/0</f><v>#DIV/0!</v></c>"),
        "{sheet_xml}"
    );
    assert!(
        sheet_xml
            .contains("t=\"str\"><f>IF(B3&gt;10,&quot;ok&quot;,&quot;no&quot;)</f><v>ok</v></c>"),
        "{sheet_xml}"
    );

    // Independent reader verification via calamine: formula string AND cached value survive.
    let mut wb = Xlsx::new(Cursor::new(&bytes)).expect("open xlsx with calamine");
    assert!(wb.has_1904_epoch());
    let formulas = wb.worksheet_formula("Budget").expect("read formulas");
    assert_eq!(
        formulas.get_value((3, 1)).map(String::as_str),
        Some("SUM(B3:B3)")
    );
    let range = wb.worksheet_range("Budget").expect("read cached range");
    assert_eq!(range.get_value((3, 1)), Some(&calamine::Data::Float(12.5)));
}
