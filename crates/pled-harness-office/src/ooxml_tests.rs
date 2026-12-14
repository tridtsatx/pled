use std::io::{Cursor, Write};

use super::*;

#[test]
fn read_xml_with_budget_stops_deflated_bomb_and_tracks_remaining_budget() {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    writer.start_file("a.xml", opts).unwrap();
    writer.write_all(b"<a/>").unwrap();
    writer.start_file("bomb.xml", opts).unwrap();
    writer.write_all(&vec![b' '; 10_000]).unwrap();
    let bytes = writer.finish().unwrap().into_inner();

    let mut zip = open_with_limits(&bytes, MAX_ZIP_ENTRIES).unwrap();
    let mut budget = 1024u64;
    assert_eq!(
        read_xml_with_budget(&mut zip, "a.xml", &mut budget).unwrap(),
        "<a/>"
    );
    assert_eq!(budget, 1020);
    assert!(
        read_optional_xml_with_budget(&mut zip, "missing.xml", &mut budget)
            .unwrap()
            .is_none()
    );
    let err = read_xml_with_budget(&mut zip, "bomb.xml", &mut budget).unwrap_err();
    assert!(matches!(err, OfficeError::Limit(_)), "{err}");
}

#[test]
fn open_with_limits_rejects_oversized_input_and_zip_bomb_ratio() {
    let oversized = vec![0u8; MAX_FILE_BYTES + 1];
    assert!(matches!(
        open_with_limits(&oversized, MAX_ZIP_ENTRIES),
        Err(OfficeError::Limit(_))
    ));

    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    writer.start_file("bomb.xml", opts).unwrap();
    writer.write_all(&vec![b' '; 2 * 1024 * 1024]).unwrap();
    let bomb = writer.finish().unwrap().into_inner();
    assert!(matches!(
        open_with_limits(&bomb, MAX_ZIP_ENTRIES),
        Err(OfficeError::Limit(_))
    ));
}
