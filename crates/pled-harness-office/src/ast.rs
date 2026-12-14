//! Canonical AST for Office documents, presentations, and workbooks.
//!
//! Ported from plexify `apps/converter/src/ast.rs` and `packages/docs-engine/src/types.ts`.

use serde::{Deserialize, Serialize};

pub use crate::ast_captions::{
    DEFAULT_FIGURES_TITLE, EMPTY_FIGURES_TEXT, FigureEntry, figure_entries, formula_number,
    is_table_caption, table_caption_number,
};

/// Parser-enforced structural limits (mirrored from `docs-engine/src/types.ts`).
pub mod limits {
    pub const MAX_SLIDES: usize = 40;
    pub const MAX_CHART_LABELS: usize = 12;
    pub const MAX_CHART_SERIES: usize = 5;
    pub const MAX_IMAGES: usize = 10;
    pub const MAX_DIAGRAMS: usize = 20;
    pub const MAX_DIAGRAM_SPEC_LEN: usize = 40_000;
    pub const MAX_CHART_SPEC_LEN: usize = 60_000;
    pub const MAX_STATS: usize = 4;
    pub const MAX_CARDS: usize = 6;
    pub const MAX_TEXT_LEN: usize = 8_000;
    pub const MAX_DEPTH: usize = 32;
    pub const MAX_NODES: usize = 5_000;
    pub const MAX_LIST_DEPTH: usize = 6;
    pub const MAX_FOOTNOTES: usize = 100;

    pub const WORKBOOK_MAX_SHEETS: usize = 32;
    pub const WORKBOOK_MAX_ROWS: usize = 10_000;
    pub const WORKBOOK_MAX_COLS: usize = 256;
    pub const WORKBOOK_MAX_CELLS: usize = 100_000;
    pub const WORKBOOK_MAX_CELL_TEXT_UNITS: usize = 32_767;
    pub const WORKBOOK_MAX_TOTAL_TEXT_UNITS: usize = 4 * 1024 * 1024;
    pub const WORKBOOK_MAX_STYLES: usize = 1_024;
    pub const WORKBOOK_MAX_FORMULA_LEN: usize = 8_192;
}

/// Placeholders allowed inside `<header>` / `<footer>` text.
pub const PAGE_TOKEN: &str = "{{page}}";
pub const PAGES_TOKEN: &str = "{{pages}}";

/// Supported slide layouts.
pub const LAYOUTS: &[&str] = &[
    "title",
    "section",
    "content",
    "two-column",
    "image-left",
    "image-right",
    "image-full",
    "quote",
    "stats",
    "split",
    "hero",
];

/// Overridable theme color keys on `<presentation>`.
pub const THEME_OVERRIDE_KEYS: &[&str] = &["bg", "surface", "text", "muted", "accent", "accent2"];

/// Body fonts accepted by `<document style="gost" font="…">`.
pub const DOCUMENT_FONTS: &[&str] = &["Times New Roman", "PT Astra Serif", "Arial", "PT Sans"];

/// Top-level document AST: `<document>`, `<presentation>`, or `<workbook>`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Doc {
    Document {
        children: Vec<Block>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<PageSetup>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        header: Option<Running>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        footer: Option<Running>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        footnotes: Option<Vec<Footnote>>,
    },
    Presentation {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        theme: Option<String>,
        #[serde(
            default,
            rename = "themeOverrides",
            skip_serializing_if = "Option::is_none"
        )]
        theme_overrides: Option<ThemeOverrides>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        brand: Option<String>,
        slides: Vec<Slide>,
    },
    Workbook {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(
            default,
            rename = "dateSystem",
            deserialize_with = "present",
            skip_serializing_if = "Option::is_none"
        )]
        date_system: Option<WorkbookDateSystem>,
        worksheets: Vec<Worksheet>,
    },
}

impl Doc {
    pub fn root_name(&self) -> &'static str {
        match self {
            Self::Document { .. } => "document",
            Self::Presentation { .. } => "presentation",
            Self::Workbook { .. } => "workbook",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkbookDateSystem {
    #[serde(rename = "1900")]
    Excel1900,
    #[serde(rename = "1904")]
    Excel1904,
}

fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RangeRef {
    pub sheet: String,
    pub range: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkbookFilterCondition {
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkbookFilterColumn {
    pub column: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<WorkbookFilterCondition>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkbookFilter {
    pub range: String,
    pub columns: Vec<WorkbookFilterColumn>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkbookChartSeries {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub categories: Option<RangeRef>,
    pub values: RangeRef,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkbookChartAnchor {
    pub row: usize,
    pub col: usize,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkbookChart {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub series: Vec<WorkbookChartSeries>,
    pub anchor: WorkbookChartAnchor,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Worksheet {
    pub name: String,
    pub rows: Vec<Vec<WorkbookCell>>,
    #[serde(
        default,
        rename = "columnWidths",
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub column_widths: Option<Vec<f64>>,
    #[serde(
        default,
        rename = "rowHeights",
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub row_heights: Option<Vec<f64>>,
    #[serde(
        default,
        rename = "freezeRows",
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub freeze_rows: Option<usize>,
    #[serde(
        default,
        rename = "freezeColumns",
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub freeze_columns: Option<usize>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub filter: Option<WorkbookFilter>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub charts: Option<Vec<WorkbookChart>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkbookCell {
    #[serde(rename = "type")]
    pub kind: String,
    pub value: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub colspan: Option<usize>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub rowspan: Option<usize>,
}

/// Sheet geometry and base typography for a document (`<document style="gost">`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PageSetup {
    #[serde(default, rename = "widthPt", skip_serializing_if = "Option::is_none")]
    pub width_pt: Option<f32>,
    #[serde(default, rename = "heightPt", skip_serializing_if = "Option::is_none")]
    pub height_pt: Option<f32>,
    #[serde(
        default,
        rename = "marginTopPt",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_top_pt: Option<f32>,
    #[serde(
        default,
        rename = "marginRightPt",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_right_pt: Option<f32>,
    #[serde(
        default,
        rename = "marginBottomPt",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_bottom_pt: Option<f32>,
    #[serde(
        default,
        rename = "marginLeftPt",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_left_pt: Option<f32>,
    #[serde(
        default,
        rename = "bodySizePt",
        skip_serializing_if = "Option::is_none"
    )]
    pub body_size_pt: Option<f32>,
    #[serde(
        default,
        rename = "lineHeight",
        skip_serializing_if = "Option::is_none"
    )]
    pub line_height: Option<f32>,
    #[serde(
        default,
        rename = "pageNumbers",
        skip_serializing_if = "Option::is_none"
    )]
    pub page_numbers: Option<PageNumbers>,
    #[serde(
        default,
        rename = "fontFamily",
        skip_serializing_if = "Option::is_none"
    )]
    pub font_family: Option<String>,
    #[serde(
        default,
        rename = "firstLineIndentPt",
        skip_serializing_if = "Option::is_none"
    )]
    pub first_line_indent_pt: Option<f32>,
    #[serde(default, rename = "textAlign", skip_serializing_if = "Option::is_none")]
    pub text_align: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageNumbers {
    Gost,
    #[serde(other)]
    Unknown,
}

impl PageSetup {
    /// GOST 7.32-2017 page profile for `<document style="gost">`.
    pub fn gost() -> Self {
        Self {
            width_pt: Some(595.28),
            height_pt: Some(841.89),
            margin_top_pt: Some(56.69),
            margin_right_pt: Some(42.52),
            margin_bottom_pt: Some(56.69),
            margin_left_pt: Some(85.04),
            body_size_pt: Some(14.0),
            line_height: Some(1.5),
            page_numbers: Some(PageNumbers::Gost),
            font_family: Some("Times New Roman".into()),
            first_line_indent_pt: Some(35.43),
            text_align: Some("justify".into()),
        }
    }

    pub fn gost_numbering(page: Option<&PageSetup>) -> bool {
        page.and_then(|p| p.page_numbers) == Some(PageNumbers::Gost)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThemeOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent2: Option<String>,
}

impl ThemeOverrides {
    pub fn is_empty(&self) -> bool {
        self.bg.is_none()
            && self.surface.is_none()
            && self.text.is_none()
            && self.muted.is_none()
            && self.accent.is_none()
            && self.accent2.is_none()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Slide {
    #[serde(default)]
    pub layout: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eyebrow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<Vec<Run>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<Vec<Run>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<Vec<Block>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Vec<Block>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames: Option<Vec<crate::frames::Frame>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Card {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Block {
    Heading {
        level: u8,
        runs: Vec<Run>,
    },
    Paragraph {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        align: Option<String>,
        runs: Vec<Run>,
    },
    List {
        items: Vec<Vec<Run>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ordered: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sublists: Option<Vec<Option<Box<Block>>>>,
    },
    Toc {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(rename = "maxLevel", default = "default_toc_level")]
        max_level: u8,
    },
    Figures {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    PageBreak,
    Table {
        rows: Vec<Vec<Vec<Run>>>,
    },
    Image {
        src: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fit: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<String>,
        #[serde(
            default,
            rename = "maxWidthPt",
            skip_serializing_if = "Option::is_none"
        )]
        max_width_pt: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credit: Option<String>,
    },
    Chart {
        kind: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        labels: Vec<String>,
        series: Vec<ChartSeries>,
    },
    /// Browser-rendered diagram spec (`<diagram type="…">`). Unsupported in stage 1 export.
    Diagram {
        #[serde(rename = "diagramType")]
        diagram_type: String,
        spec: String,
    },
    /// Browser-rendered JSON chart spec (`<chart type="…">`). Unsupported in stage 1 export.
    #[serde(rename = "chartSpec")]
    ChartSpec {
        #[serde(rename = "chartType")]
        chart_type: String,
        spec: String,
    },
    /// Browser-rendered LaTeX formula (`<formula>`). Unsupported in stage 1 export.
    Formula {
        latex: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        number: Option<String>,
    },
    Quote {
        runs: Vec<Run>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        author: Option<String>,
    },
    Stat {
        value: String,
        label: String,
    },
    #[serde(rename = "bigNumber")]
    BigNumber {
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Cards {
        cards: Vec<Card>,
    },
    Price {
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Cta {
        text: String,
    },
}

impl Block {
    pub fn dsl_tag(&self) -> &'static str {
        match self {
            Self::Heading { .. } => "heading",
            Self::Paragraph { .. } => "paragraph",
            Self::List { .. } => "list",
            Self::Toc { .. } => "toc",
            Self::Figures { .. } => "figures",
            Self::PageBreak => "pagebreak",
            Self::Table { .. } => "table",
            Self::Image { .. } => "image",
            Self::Chart { .. } | Self::ChartSpec { .. } => "chart",
            Self::Diagram { .. } => "diagram",
            Self::Formula { .. } => "formula",
            Self::Quote { .. } => "quote",
            Self::Stat { .. } => "stat",
            Self::BigNumber { .. } => "big-number",
            Self::Cards { .. } => "cards",
            Self::Price { .. } => "price",
            Self::Cta { .. } => "cta",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Running {
    pub runs: Vec<Run>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Footnote {
    pub id: u32,
    pub runs: Vec<Run>,
}

fn default_toc_level() -> u8 {
    3
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChartSeries {
    pub name: String,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    #[serde(default)]
    pub style: RunStyle,
    #[serde(
        default,
        rename = "footnoteId",
        skip_serializing_if = "Option::is_none"
    )]
    pub footnote_id: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RunStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mono: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sup: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[cfg(test)]
#[path = "ast_tests.rs"]
mod ast_tests;
