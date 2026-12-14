//! Native `.pptx` OOXML package writer.
//!
//! Lays out source slides through [`crate::deck::layout_presentation_for_export`]
//! when slides do not already carry explicit `<frames>`, then translates every
//! frame deterministically to DrawingML.
//!
//! Ported from plexify `apps/converter/src/pptx/mod.rs`.

mod color;
mod geom;
mod parts;
mod shapes;
mod slide;

use std::borrow::Cow;
use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

use crate::ast::Doc;
use crate::error::OfficeError;

/// Render a `Doc::Presentation` AST to deterministic `.pptx` bytes.
///
/// Rejects unsupported stage-1 nodes (`<diagram>`, `<formula>`, `<chart type="…">`)
/// with [`OfficeError::UnsupportedNode`].
pub fn render(doc: &Doc) -> Result<Vec<u8>, OfficeError> {
    let Doc::Presentation { slides, .. } = doc else {
        return Err(OfficeError::IncompatibleFormat {
            root: doc.root_name(),
            format: "pptx",
            expected: match doc {
                Doc::Document { .. } => "docx",
                Doc::Presentation { .. } => "pptx",
                Doc::Workbook { .. } => "xlsx",
            },
        });
    };

    let needs_layout = slides.iter().any(|s| s.frames.is_none());
    let laid_doc: Cow<'_, Doc> = if needs_layout {
        Cow::Owned(crate::deck::layout_presentation_for_export(doc))
    } else {
        Cow::Borrowed(doc)
    };
    let Doc::Presentation { slides, .. } = laid_doc.as_ref() else {
        return Err(OfficeError::Render("internal layout error".into()));
    };

    let mut built = Vec::with_capacity(slides.len());
    for (i, s) in slides.iter().enumerate() {
        let frames = s.frames.as_deref().ok_or_else(|| {
            OfficeError::Render("presentation slide missing layout frames".into())
        })?;
        built.push((
            slide::build(frames, i + 1)?,
            s.notes.clone().unwrap_or_default(),
        ));
    }

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default());

    let put = |zip: &mut ZipWriter<Cursor<Vec<u8>>>,
               name: &str,
               data: &[u8]|
     -> Result<(), OfficeError> {
        zip.start_file(name, opts)
            .map_err(|e| OfficeError::Render(format!("pptx zip start_file failed: {e}")))?;
        zip.write_all(data)?;
        Ok(())
    };

    let n = built.len();
    put(
        &mut zip,
        "[Content_Types].xml",
        parts::content_types(n).as_bytes(),
    )?;
    put(&mut zip, "_rels/.rels", parts::root_rels().as_bytes())?;
    put(&mut zip, "docProps/app.xml", parts::app_props(n).as_bytes())?;
    put(
        &mut zip,
        "docProps/core.xml",
        parts::core_props().as_bytes(),
    )?;
    put(
        &mut zip,
        "ppt/presentation.xml",
        parts::presentation(n, geom::page_emu()).as_bytes(),
    )?;
    put(
        &mut zip,
        "ppt/_rels/presentation.xml.rels",
        parts::presentation_rels(n).as_bytes(),
    )?;
    put(&mut zip, "ppt/presProps.xml", parts::PRES_PROPS.as_bytes())?;
    put(&mut zip, "ppt/viewProps.xml", parts::VIEW_PROPS.as_bytes())?;
    put(
        &mut zip,
        "ppt/tableStyles.xml",
        parts::TABLE_STYLES.as_bytes(),
    )?;
    put(&mut zip, "ppt/theme/theme1.xml", parts::THEME1.as_bytes())?;
    put(
        &mut zip,
        "ppt/slideMasters/slideMaster1.xml",
        parts::SLIDE_MASTER1.as_bytes(),
    )?;
    put(
        &mut zip,
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        parts::slide_master_rels().as_bytes(),
    )?;
    put(
        &mut zip,
        "ppt/slideLayouts/slideLayout1.xml",
        parts::SLIDE_LAYOUT1.as_bytes(),
    )?;
    put(
        &mut zip,
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        parts::slide_layout_rels().as_bytes(),
    )?;
    put(
        &mut zip,
        "ppt/notesMasters/notesMaster1.xml",
        parts::NOTES_MASTER1.as_bytes(),
    )?;
    put(
        &mut zip,
        "ppt/notesMasters/_rels/notesMaster1.xml.rels",
        parts::notes_master_rels().as_bytes(),
    )?;

    for (i, (s, notes)) in built.iter().enumerate() {
        let idx = i + 1;
        put(
            &mut zip,
            &format!("ppt/slides/slide{idx}.xml"),
            s.xml.as_bytes(),
        )?;
        let media_names: Vec<String> = s.media.iter().map(|m| m.name.clone()).collect();
        put(
            &mut zip,
            &format!("ppt/slides/_rels/slide{idx}.xml.rels"),
            parts::slide_rels(idx, &media_names).as_bytes(),
        )?;
        put(
            &mut zip,
            &format!("ppt/notesSlides/notesSlide{idx}.xml"),
            parts::notes_slide(idx, notes).as_bytes(),
        )?;
        put(
            &mut zip,
            &format!("ppt/notesSlides/_rels/notesSlide{idx}.xml.rels"),
            parts::notes_slide_rels(idx).as_bytes(),
        )?;
    }
    for (s, _) in &built {
        for m in &s.media {
            put(&mut zip, &format!("ppt/media/{}", m.name), &m.data)?;
        }
    }

    zip.finish()
        .map(|c| c.into_inner())
        .map_err(|e| OfficeError::Render(format!("pptx zip finish failed: {e}")))
}

#[cfg(test)]
#[path = "pptx_tests.rs"]
mod pptx_tests;
