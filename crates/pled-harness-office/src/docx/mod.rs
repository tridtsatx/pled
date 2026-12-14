//! DOCX writer: canonical `Doc::Document` AST → OOXML `.docx` bytes.
//!
//! Ported from plexify `apps/converter/src/docx.rs`.

mod paper;
mod repack;
mod runs;

use std::collections::BTreeMap;
use std::io::Cursor;

use docx_rs::{
    AbstractNumbering, AlignmentType, BreakType, Docx, FieldCharType, Footer, Header, IndentLevel,
    InstrText, InstrToC, Numbering, NumberingId, Paragraph, Pic, Run as DocxRun, Shading, ShdType,
    SpecialIndentType, Tab, TabValueType, Table, TableCell, TableRow, VAlignType, WidthType,
};

use crate::ast::{
    Block, DEFAULT_FIGURES_TITLE, Doc, EMPTY_FIGURES_TEXT, FigureEntry, Footnote, PAGE_TOKEN,
    PageSetup, Run, RunStyle, Running, figure_entries, formula_number, is_table_caption,
};
use crate::error::OfficeError;

use self::paper::Paper;
pub(crate) use self::runs::normalize_color;
use self::runs::{
    LIST_HANGING, MAX_LIST_DEPTH, bullet_abstract_numbering, cell_borders, clamp_pic,
    decimal_abstract_numbering, decode_data_image, footnote_reference_style, footnote_text_style,
    heading_style, list_indent, make_run, running_paragraph, table_borders,
};
#[cfg(test)]
pub(crate) use self::runs::{Piece, split_page_tokens};

const FIRST_NUMBERING_ID: usize = 2;
const MAX_PIC_WIDTH_EMU: u32 = 5_900_000;
const MAX_PIC_HEIGHT_EMU: u32 = 3_570_000;
const EMU_PER_PT: f32 = 12_700.0;
const RIGHT_TAB_INSET: usize = 28;

/// Render a `Doc::Document` AST to `.docx` bytes.
///
/// Rejects unsupported stage-1 nodes (`<diagram>`, `<formula>`, `<chart type="…">`)
/// with [`OfficeError::UnsupportedNode`] instead of emitting a partial document.
pub fn render(doc: &Doc) -> Result<Vec<u8>, OfficeError> {
    let Doc::Document {
        children,
        header,
        footer,
        footnotes,
        page,
    } = doc
    else {
        return Err(OfficeError::IncompatibleFormat {
            root: doc.root_name(),
            format: "docx",
            expected: match doc {
                Doc::Document { .. } => "docx",
                Doc::Presentation { .. } => "pptx",
                Doc::Workbook { .. } => "xlsx",
            },
        });
    };

    check_supported_blocks(children)?;
    let blocks = children.as_slice();
    let paper = page.as_ref().map(Paper::new);
    let mut d = match &paper {
        Some(p) if p.gost() => p
            .apply(Docx::new())
            .add_style(p.heading_style(1))
            .add_style(p.heading_style(2))
            .add_style(p.heading_style(3)),
        _ => {
            let d = paper
                .as_ref()
                .map_or_else(Docx::new, |p| p.apply(Docx::new()));
            d.add_style(heading_style(1, 36))
                .add_style(heading_style(2, 28))
                .add_style(heading_style(3, 22))
        }
    };

    let mut ctx = Ctx::new(footnotes.as_deref(), figure_entries(blocks), paper);
    if ctx.notes.is_used() {
        d = d
            .add_style(footnote_text_style())
            .add_style(footnote_reference_style());
    }

    let mut i = 0;
    while i < blocks.len() {
        let b = &blocks[i];
        if matches!(b, Block::PageBreak)
            && matches!(
                blocks.get(i + 1),
                Some(Block::Heading { .. } | Block::Paragraph { .. })
            )
        {
            ctx.break_before = true;
            i += 1;
            continue;
        }
        if let Some(number) = formula_number(blocks.get(i + 1))
            && let Some(p) = numbered_formula(b, &number, &mut ctx)
        {
            d = d.add_paragraph(p);
            i += 2;
            continue;
        }
        d = add_block(d, b, &mut ctx)?;
        i += 1;
    }

    if let Some(h) = header {
        d = d.header(Header::new().add_paragraph(running_paragraph(h)));
    }
    let auto_number = footer.is_none() && PageSetup::gost_numbering(page.as_ref());
    if let Some(f) = footer {
        d = d.footer(Footer::new().add_paragraph(running_paragraph(f)));
    } else if auto_number {
        let number = Running {
            runs: vec![Run {
                text: PAGE_TOKEN.into(),
                style: RunStyle::default(),
                footnote_id: None,
            }],
            align: Some("center".into()),
        };
        d = d
            .footer(Footer::new().add_paragraph(running_paragraph(&number)))
            .first_footer(Footer::new().add_paragraph(Paragraph::new()));
    }

    for a in ctx.lists.abstracts {
        d = d.add_abstract_numbering(a);
    }
    for n in ctx.lists.numberings {
        d = d.add_numbering(n);
    }

    let mut buf = Cursor::new(Vec::new());
    d.build()
        .pack(&mut buf)
        .map_err(|e| OfficeError::Render(format!("docx pack failed: {e}")))?;
    let bytes = buf.into_inner();

    let running = header.is_some() || footer.is_some() || auto_number;
    if ctx.notes.is_used() || running || ctx.repeat_headers {
        return repack::repack(bytes, &ctx.notes, running, ctx.repeat_headers);
    }
    Ok(bytes)
}

fn check_supported_blocks(blocks: &[Block]) -> Result<(), OfficeError> {
    for block in blocks {
        match block {
            Block::Diagram { diagram_type, .. } => {
                return Err(OfficeError::UnsupportedNode(format!(
                    "<diagram type=\"{diagram_type}\"> requires browser rasterization and is not supported in stage 1"
                )));
            }
            Block::Formula { .. } => {
                return Err(OfficeError::UnsupportedNode(
                    "<formula> requires browser rasterization and is not supported in stage 1"
                        .into(),
                ));
            }
            Block::ChartSpec { chart_type, .. } => {
                return Err(OfficeError::UnsupportedNode(format!(
                    "<chart type=\"{chart_type}\"> JSON chart specs require browser rasterization and are not supported in stage 1; use <chart kind=\"bar|line|pie|doughnut|area\"> with <labels>/<series> instead"
                )));
            }
            Block::BigNumber { .. }
            | Block::Cards { .. }
            | Block::Price { .. }
            | Block::Cta { .. } => {
                return Err(OfficeError::UnsupportedNode(format!(
                    "<{}> is a slide-only block and cannot be exported to DOCX",
                    block.dsl_tag()
                )));
            }
            Block::Heading { .. }
            | Block::Paragraph { .. }
            | Block::List { .. }
            | Block::Toc { .. }
            | Block::Figures { .. }
            | Block::PageBreak
            | Block::Table { .. }
            | Block::Image { .. }
            | Block::Chart { .. }
            | Block::Quote { .. }
            | Block::Stat { .. } => {}
        }
    }
    Ok(())
}

struct Ctx<'a> {
    notes: Notes<'a>,
    lists: ListNumbering,
    figures: Vec<FigureEntry>,
    paper: Option<Paper>,
    break_before: bool,
    repeat_headers: bool,
}

impl<'a> Ctx<'a> {
    fn new(
        footnotes: Option<&'a [Footnote]>,
        figures: Vec<FigureEntry>,
        paper: Option<Paper>,
    ) -> Self {
        Self {
            notes: Notes::new(footnotes),
            lists: ListNumbering::default(),
            figures,
            paper,
            break_before: false,
            repeat_headers: false,
        }
    }

    fn text_width_twips(&self) -> usize {
        self.paper
            .as_ref()
            .map_or(11906 - 1701 - 1701, Paper::text_width_twips)
    }

    fn picture_box(&self) -> (u32, u32) {
        self.paper
            .as_ref()
            .map_or((MAX_PIC_WIDTH_EMU, MAX_PIC_HEIGHT_EMU), Paper::picture_box)
    }
}

pub(crate) struct Notes<'a> {
    by_ast_id: BTreeMap<u32, usize>,
    bodies: Vec<(usize, &'a [Run])>,
}

impl<'a> Notes<'a> {
    fn new(footnotes: Option<&'a [Footnote]>) -> Self {
        let mut by_ast_id = BTreeMap::new();
        let mut bodies = Vec::new();
        for f in footnotes.unwrap_or(&[]) {
            if by_ast_id.contains_key(&f.id) {
                continue;
            }
            let word_id = bodies.len() + 1;
            by_ast_id.insert(f.id, word_id);
            bodies.push((word_id, f.runs.as_slice()));
        }
        Self { by_ast_id, bodies }
    }

    pub(crate) fn is_used(&self) -> bool {
        !self.bodies.is_empty()
    }

    pub(crate) fn bodies(&self) -> &[(usize, &'a [Run])] {
        &self.bodies
    }

    pub(crate) fn word_id(&self, ast_id: u32) -> Option<usize> {
        self.by_ast_id.get(&ast_id).copied()
    }

    pub(crate) fn body(&self, word_id: usize) -> &'a [Run] {
        self.bodies
            .iter()
            .find(|(id, _)| *id == word_id)
            .map(|(_, runs)| *runs)
            .unwrap_or(&[])
    }
}

#[derive(Default)]
struct ListNumbering {
    abstracts: Vec<AbstractNumbering>,
    numberings: Vec<Numbering>,
    bullet: Option<usize>,
    allocated: usize,
}

impl ListNumbering {
    fn next_id(&mut self) -> usize {
        let id = FIRST_NUMBERING_ID + self.allocated;
        self.allocated += 1;
        id
    }

    fn bullet_num_id(&mut self) -> usize {
        if let Some(id) = self.bullet {
            return id;
        }
        let id = self.next_id();
        self.abstracts.push(bullet_abstract_numbering(id));
        self.numberings.push(Numbering::new(id, id));
        self.bullet = Some(id);
        id
    }

    fn ordered_num_id(&mut self, base_depth: usize) -> usize {
        let id = self.next_id();
        self.abstracts
            .push(decimal_abstract_numbering(id, base_depth));
        self.numberings.push(Numbering::new(id, id));
        id
    }
}

fn add_block(mut d: Docx, b: &Block, ctx: &mut Ctx<'_>) -> Result<Docx, OfficeError> {
    match b {
        Block::Heading { level, runs } => {
            let style_id = format!("Heading{}", level.min(&3));
            let mut p = Paragraph::new()
                .style(&style_id)
                .page_break_before(take_break(ctx));
            if let Some(paper) = ctx.paper.as_ref().filter(|p| p.gost()) {
                let text: String = runs.iter().map(|r| r.text.as_str()).collect();
                p = paper.heading(p, &text);
            }
            for r in runs {
                p = p.add_run(make_run(r, &ctx.notes));
            }
            d = d.add_paragraph(p);
        }
        Block::Paragraph { align, runs } => {
            let mut p = Paragraph::new().page_break_before(take_break(ctx));
            if let Some(a) = align {
                p = p.align(match a.as_str() {
                    "center" => AlignmentType::Center,
                    "right" => AlignmentType::Right,
                    _ => AlignmentType::Left,
                });
            } else if let Some(paper) = &ctx.paper {
                p = paper.body(p);
            }
            if is_table_caption(runs) {
                p = p.keep_next(true);
            }
            for r in runs {
                p = p.add_run(make_run(r, &ctx.notes));
            }
            d = d.add_paragraph(p);
        }
        Block::List {
            items,
            ordered,
            sublists,
        } => {
            d = add_list(
                d,
                ctx,
                items,
                ordered.unwrap_or(false),
                sublists.as_deref(),
                0,
                None,
            );
        }
        Block::Table { rows } => {
            const HEADER_FILL: &str = "2563eb";
            const TABLE_WIDTH_DXA: usize = 9000;
            let paper = ctx.paper.is_some();
            let border = if paper { "000000" } else { "999999" };
            let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
            let col_w = TABLE_WIDTH_DXA / cols;

            let table_rows: Vec<TableRow> = rows
                .iter()
                .enumerate()
                .map(|(ri, row)| {
                    let is_header = ri == 0;
                    let cells: Vec<TableCell> = row
                        .iter()
                        .map(|cell| {
                            let mut p = Paragraph::new();
                            if let Some(paper) = &ctx.paper {
                                p = paper.cell(p);
                            }
                            for r in cell {
                                let run = make_run(r, &ctx.notes);
                                p = p.add_run(match (is_header, paper) {
                                    (false, _) => run,
                                    (true, true) => run.bold(),
                                    (true, false) => run.bold().color("ffffff"),
                                });
                            }
                            let mut tc = TableCell::new()
                                .add_paragraph(p)
                                .width(col_w, WidthType::Dxa)
                                .vertical_align(VAlignType::Center)
                                .set_borders(cell_borders(border));
                            if is_header && !paper {
                                tc = tc.shading(
                                    Shading::new()
                                        .shd_type(ShdType::Clear)
                                        .color("auto")
                                        .fill(HEADER_FILL),
                                );
                            }
                            tc
                        })
                        .collect();
                    TableRow::new(cells).cant_split()
                })
                .collect();

            let table = Table::new(table_rows)
                .set_grid(vec![col_w; cols])
                .width(TABLE_WIDTH_DXA, WidthType::Dxa)
                .set_borders(table_borders(border));
            d = d.add_table(table);
            ctx.repeat_headers |= rows.len() > 1;
        }
        Block::Image {
            src,
            alt,
            fit,
            max_width_pt,
            credit,
        } => {
            if let Some(pic) = decode_data_image(src) {
                let (box_w, box_h) = ctx.picture_box();
                let box_w = max_width_pt
                    .filter(|w| w.is_finite() && *w > 0.0)
                    .map_or(box_w, |w| box_w.min((w * EMU_PER_PT) as u32));
                let pic = clamp_pic(pic, fit.as_deref(), (box_w, box_h));
                d = d.add_paragraph(
                    Paragraph::new()
                        .align(AlignmentType::Center)
                        .keep_next(true)
                        .add_run(DocxRun::new().add_image(pic)),
                );
            } else {
                let label = alt.as_deref().unwrap_or("");
                d = d.add_paragraph(
                    Paragraph::new().add_run(
                        DocxRun::new()
                            .add_text(format!("[image: {label}]"))
                            .italic(),
                    ),
                );
            }
            if let Some(c) = credit.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                d = d.add_paragraph(
                    Paragraph::new()
                        .align(AlignmentType::Center)
                        .add_run(DocxRun::new().add_text(c).italic().size(18)),
                );
            }
        }
        Block::Chart { .. } => {
            let png = crate::chart::render_chart(b)?;
            let pic = Pic::new_with_dimensions(png, 900, 540);
            let pic = clamp_pic(pic, Some("contain"), ctx.picture_box());
            d = d.add_paragraph(
                Paragraph::new()
                    .align(AlignmentType::Center)
                    .add_run(DocxRun::new().add_image(pic)),
            );
        }
        Block::Quote { runs, author } => {
            let mut p = Paragraph::new().indent(Some(720), None, None, None);
            for r in runs {
                p = p.add_run(make_run(r, &ctx.notes).italic());
            }
            if let Some(a) = author {
                p = p.add_run(DocxRun::new().add_text(format!("  — {a}")).italic());
            }
            d = d.add_paragraph(p);
        }
        Block::Stat { value, label } => {
            d = d.add_paragraph(
                Paragraph::new()
                    .add_run(DocxRun::new().add_text(value).bold().size(56))
                    .add_run(DocxRun::new().add_text(format!("  {label}"))),
            );
        }
        Block::Toc { title, max_level } => {
            if let Some(t) = title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                d = d.add_paragraph(service_title(ctx, t));
            }
            let max = (*max_level).clamp(1, 9) as usize;
            d = d.add_paragraph(
                Paragraph::new().add_run(
                    DocxRun::new()
                        .add_field_char(FieldCharType::Begin, true)
                        .add_instr_text(InstrText::TOC(
                            InstrToC::new().heading_styles_range(1, max),
                        ))
                        .add_field_char(FieldCharType::End, false),
                ),
            );
        }
        Block::Figures { title } => {
            let head = title.as_deref().map(str::trim).filter(|t| !t.is_empty());
            d = d.add_paragraph(service_title(ctx, head.unwrap_or(DEFAULT_FIGURES_TITLE)));
            if ctx.figures.is_empty() {
                d = d.add_paragraph(
                    Paragraph::new().add_run(DocxRun::new().add_text(EMPTY_FIGURES_TEXT).italic()),
                );
            }
            for e in ctx.figures.clone() {
                d = d.add_paragraph(Paragraph::new().add_run(DocxRun::new().add_text(&e.text)));
            }
        }
        Block::PageBreak => {
            d = d
                .add_paragraph(Paragraph::new().add_run(DocxRun::new().add_break(BreakType::Page)));
        }
        Block::Diagram { .. }
        | Block::ChartSpec { .. }
        | Block::Formula { .. }
        | Block::BigNumber { .. }
        | Block::Cards { .. }
        | Block::Price { .. }
        | Block::Cta { .. } => {
            return Err(OfficeError::UnsupportedNode(format!(
                "<{}> is not supported in DOCX export",
                b.dsl_tag()
            )));
        }
    }
    Ok(d)
}

fn add_list(
    mut d: Docx,
    ctx: &mut Ctx<'_>,
    items: &[Vec<Run>],
    ordered: bool,
    sublists: Option<&[Option<Box<Block>>]>,
    depth: usize,
    chain: Option<(usize, usize)>,
) -> Docx {
    if items.is_empty() {
        return d;
    }
    let depth = depth.min(MAX_LIST_DEPTH - 1);

    let (num_id, ilvl, child_chain) = if ordered {
        let (id, base) = match chain {
            Some(c) => c,
            None => (ctx.lists.ordered_num_id(depth), depth),
        };
        (id, depth - base, Some((id, base)))
    } else {
        (ctx.lists.bullet_num_id(), depth, None)
    };

    for (i, item) in items.iter().enumerate() {
        let mut p = Paragraph::new()
            .numbering(NumberingId::new(num_id), IndentLevel::new(ilvl))
            .indent(
                Some(list_indent(depth)),
                Some(SpecialIndentType::Hanging(LIST_HANGING)),
                None,
                None,
            );
        for r in item {
            p = p.add_run(make_run(r, &ctx.notes));
        }
        d = d.add_paragraph(p);

        if let Some(Some(sub)) = sublists.and_then(|s| s.get(i))
            && let Block::List {
                items,
                ordered,
                sublists,
            } = sub.as_ref()
        {
            d = add_list(
                d,
                ctx,
                items,
                ordered.unwrap_or(false),
                sublists.as_deref(),
                depth + 1,
                child_chain,
            );
        }
    }
    d
}

fn numbered_formula(b: &Block, number: &str, ctx: &mut Ctx<'_>) -> Option<Paragraph> {
    let Block::Image {
        src,
        fit,
        max_width_pt,
        ..
    } = b
    else {
        return None;
    };
    let pic = decode_data_image(src)?;
    let (box_w, box_h) = ctx.picture_box();
    let box_w = max_width_pt
        .filter(|w| w.is_finite() && *w > 0.0)
        .map_or(box_w, |w| box_w.min((w * EMU_PER_PT) as u32));
    let pic = clamp_pic(pic, fit.as_deref(), (box_w, box_h));
    let width = ctx.text_width_twips();
    Some(
        Paragraph::new()
            .page_break_before(take_break(ctx))
            .add_tab(Tab::new().val(TabValueType::Center).pos(width / 2))
            .add_tab(
                Tab::new()
                    .val(TabValueType::Right)
                    .pos(width.saturating_sub(RIGHT_TAB_INSET)),
            )
            .add_run(DocxRun::new().add_tab())
            .add_run(DocxRun::new().add_image(pic))
            .add_run(DocxRun::new().add_tab().add_text(number)),
    )
}

fn take_break(ctx: &mut Ctx<'_>) -> bool {
    std::mem::take(&mut ctx.break_before)
}

fn service_title(ctx: &Ctx<'_>, text: &str) -> Paragraph {
    match ctx.paper.as_ref().filter(|p| p.gost()) {
        Some(p) => Paragraph::new()
            .align(AlignmentType::Center)
            .keep_next(true)
            .add_run(DocxRun::new().add_text(text).bold().size(p.half_points())),
        None => Paragraph::new().add_run(DocxRun::new().add_text(text).bold().size(32)),
    }
}

#[cfg(test)]
#[path = "docx_tests.rs"]
mod docx_tests;
