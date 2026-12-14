//! Tiny deterministic documents for the worker tests.

use std::io::{Cursor, Write as _};

use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// One-page PDF showing `text` in 20pt Helvetica.
pub fn text_pdf(text: &str) -> Vec<u8> {
    let mut pdf = Pdf::new();
    pdf.catalog(Ref::new(1)).pages(Ref::new(2));
    pdf.pages(Ref::new(2)).kids([Ref::new(3)]).count(1);
    pdf.type1_font(Ref::new(4)).base_font(Name(b"Helvetica"));

    let mut page = pdf.page(Ref::new(3));
    page.parent(Ref::new(2));
    page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
    page.contents(Ref::new(5));
    page.resources().fonts().pair(Name(b"F1"), Ref::new(4));
    page.finish();

    let mut content = Content::new();
    content.begin_text();
    content.set_font(Name(b"F1"), 20.0);
    content.next_line(72.0, 700.0);
    content.show(Str(text.as_bytes()));
    content.end_text();
    pdf.stream(Ref::new(5), &content.finish());
    pdf.finish()
}

fn zip_of(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in entries {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .expect("start zip entry");
        writer.write_all(body.as_bytes()).expect("write zip entry");
    }
    writer.finish().expect("finish zip").into_inner()
}

const XLSX_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

/// A one-cell workbook whose shared-string table claims `unique_count` strings: the number
/// parsers pre-size their buffers from.
pub fn xlsx_with_unique_count(unique_count: &str) -> Vec<u8> {
    let workbook = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><workbook xmlns=\"{XLSX_NS}\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
         <sheets><sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
    );
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships \
         xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" \
         Target=\"worksheets/sheet1.xml\"/></Relationships>";
    let sheet = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><worksheet xmlns=\"{XLSX_NS}\"><sheetData>\
         <row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c></row></sheetData></worksheet>"
    );
    let strings = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><sst xmlns=\"{XLSX_NS}\" count=\"1\" \
         uniqueCount=\"{unique_count}\"><si><t>hello</t></si></sst>"
    );
    zip_of(&[
        ("xl/workbook.xml", &workbook),
        ("xl/_rels/workbook.xml.rels", rels),
        ("xl/worksheets/sheet1.xml", &sheet),
        ("xl/sharedStrings.xml", &strings),
    ])
}

/// A sheet with one row repeated 100 million times, each with a 16 384-column repeated cell.
pub fn ods_repeat_bomb() -> Vec<u8> {
    let content = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
        <office:document-content \
         xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
         xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\">\
        <office:body><office:spreadsheet><table:table table:name=\"Bomb\">\
        <table:table-row table:number-rows-repeated=\"100000000\">\
        <table:table-cell office:value-type=\"string\" table:number-columns-repeated=\"16384\">\
        <text:p>x</text:p></table:table-cell></table:table-row>\
        </table:table></office:spreadsheet></office:body></office:document-content>";
    zip_of(&[
        ("mimetype", "application/vnd.oasis.opendocument.spreadsheet"),
        ("content.xml", content),
    ])
}
