//! Laid-out slide frames on the 960 x 540 pt stage.
//!
//! Ported from plexify `apps/converter/src/frames.rs` and `packages/docs-engine/src/deck/frames.ts`.

use serde::{Deserialize, Serialize};

use crate::ast::Block;

/// Stage size in points: PowerPoint 16:9 (13.333 x 7.5 in).
pub const STAGE_W: f32 = 960.0;
pub const STAGE_H: f32 = 540.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Frame {
    Text(TextFrame),
    Image(ImageFrame),
    Shape(ShapeFrame),
    Chart(ChartFrame),
    Table(TableFrame),
    /// Browser-rendered figure frame (diagram / chartSpec / formula). Rejected on stage 1 export.
    Figure(FigureFrame),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextRun {
    pub text: String,
    pub size: f32,
    pub color: String,
    pub font: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub sup: bool,
    /// Extra space after every character, points.
    #[serde(default)]
    pub tracking: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkerKind {
    Bullet,
    Number,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextMarker {
    pub text: String,
    pub kind: MarkerKind,
    pub color: String,
    pub hang: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextPara {
    pub runs: Vec<TextRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    #[serde(rename = "lineHeight")]
    pub line_height: f32,
    #[serde(default, rename = "spaceBefore")]
    pub space_before: f32,
    #[serde(default)]
    pub indent: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<TextMarker>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextFrame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub paras: Vec<TextPara>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    #[serde(default)]
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageFrame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub src: String,
    pub fit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
    #[serde(default)]
    pub radius: f32,
    #[serde(default)]
    pub role: String,
    #[serde(default, rename = "srcWidth", skip_serializing_if = "Option::is_none")]
    pub src_width: Option<u32>,
    #[serde(default, rename = "srcHeight", skip_serializing_if = "Option::is_none")]
    pub src_height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GradientStop {
    pub at: f32,
    pub color: String,
    pub opacity: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gradient {
    pub angle: f32,
    pub stops: Vec<GradientStop>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShapeFrame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub fill: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default)]
    pub radius: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<Gradient>,
    #[serde(default)]
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChartColors {
    pub series: Vec<String>,
    pub ink: String,
    pub muted: String,
    pub surface: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChartFrame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub chart: Block,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<ChartColors>,
    #[serde(default)]
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableCellFrame {
    pub paras: Vec<TextPara>,
    pub fill: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableFrame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(rename = "colWidths")]
    pub col_widths: Vec<f32>,
    #[serde(rename = "rowHeights")]
    pub row_heights: Vec<f32>,
    pub rows: Vec<Vec<TableCellFrame>>,
    pub border: String,
    pub padding: f32,
    #[serde(default)]
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FigureFrame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub block: Block,
    #[serde(default)]
    pub role: String,
}
