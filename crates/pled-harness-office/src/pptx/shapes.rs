//! DrawingML emitters: one function per frame kind returning a `<p:spTree>` child.
//!
//! Ported from plexify `apps/converter/src/pptx/shapes.rs`.

use std::fmt::Write as _;

use crate::frames::{Gradient, MarkerKind, ShapeFrame, TableFrame, TextFrame, TextPara, TextRun};

use super::color::{escape_xml, normalize_color, sanitize_font, upper_hex};
use super::geom::{Area, emu};

const SUPERSCRIPT_BASELINE: i32 = 30_000;
const FALLBACK_FONT: &str = "Arial";
const DEFAULT_SIZE: f32 = 18.0;
const TABLE_BORDER_EMU: i64 = 9_525;

fn hex(c: &str) -> String {
    upper_hex(&normalize_color(c, "000000"))
}

fn srgb(color: &str, opacity: f32) -> String {
    let val = hex(color);
    if opacity < 0.9995 {
        let alpha = (opacity.clamp(0.0, 1.0) * 100_000.0).round() as i64;
        format!("<a:srgbClr val=\"{val}\"><a:alpha val=\"{alpha}\"/></a:srgbClr>")
    } else {
        format!("<a:srgbClr val=\"{val}\"/>")
    }
}

fn centipoints(pt: f32) -> i64 {
    (pt * 100.0).round() as i64
}

pub fn xfrm(area: Area) -> String {
    format!(
        "<a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
        emu(area.x),
        emu(area.y),
        emu(area.w.max(0.0)),
        emu(area.h.max(0.0))
    )
}

pub fn prst_geom(radius: f32, area: Area) -> String {
    let short = area.w.min(area.h);
    if radius <= 0.0 || short <= 0.0 {
        return "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".to_string();
    }
    let adj = ((radius / short) * 100_000.0).round().min(50_000.0) as i64;
    format!(
        "<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {adj}\"/></a:avLst></a:prstGeom>"
    )
}

pub fn lin_angle(css_deg: f32) -> i64 {
    let deg = (css_deg - 90.0).rem_euclid(360.0);
    (f64::from(deg) * 60_000.0).round() as i64 % 21_600_000
}

fn grad_fill(g: &Gradient) -> Option<String> {
    if g.stops.len() < 2 {
        return None;
    }
    let stops: String = g
        .stops
        .iter()
        .map(|s| {
            let pos = (s.at.clamp(0.0, 1.0) * 100_000.0).round() as i64;
            let clr = srgb(&s.color, s.opacity);
            format!("<a:gs pos=\"{pos}\">{clr}</a:gs>")
        })
        .collect();
    let ang = lin_angle(g.angle);
    Some(format!(
        "<a:gradFill rotWithShape=\"1\"><a:gsLst>{stops}</a:gsLst><a:lin ang=\"{ang}\" scaled=\"0\"/></a:gradFill>"
    ))
}

pub fn shape_fill(f: &ShapeFrame) -> String {
    if let Some(g) = f.gradient.as_ref().and_then(grad_fill) {
        return g;
    }
    if let Some(g) = &f.gradient
        && let Some(s) = g.stops.first()
    {
        let clr = srgb(&s.color, s.opacity);
        return format!("<a:solidFill>{clr}</a:solidFill>");
    }
    let clr = srgb(&f.fill, f.opacity.unwrap_or(1.0));
    format!("<a:solidFill>{clr}</a:solidFill>")
}

pub fn is_background(f: &ShapeFrame) -> bool {
    let opaque = |o: f32| o >= 0.9995;
    Area::new(f.x, f.y, f.w, f.h).is_stage()
        && f.radius <= 0.0
        && match &f.gradient {
            Some(g) => g.stops.iter().all(|s| opaque(s.opacity)),
            None => opaque(f.opacity.unwrap_or(1.0)),
        }
}

pub fn background(f: &ShapeFrame) -> String {
    let fill = shape_fill(f);
    format!("<p:bg><p:bgPr>{fill}<a:effectLst/></p:bgPr></p:bg>")
}

fn run_xml(r: &TextRun) -> String {
    let sz = centipoints(r.size);
    let mut a = format!("<a:rPr sz=\"{sz}\"");
    if r.bold {
        a.push_str(" b=\"1\"");
    }
    if r.italic {
        a.push_str(" i=\"1\"");
    }
    if r.underline {
        a.push_str(" u=\"sng\"");
    }
    if r.tracking != 0.0 {
        let spc = centipoints(r.tracking);
        let _ = write!(a, " spc=\"{spc}\"");
    }
    if r.sup {
        let _ = write!(a, " baseline=\"{SUPERSCRIPT_BASELINE}\"");
    }
    let f = escape_xml(&sanitize_font(&r.font, FALLBACK_FONT));
    let clr = srgb(&r.color, 1.0);
    let text = escape_xml(&r.text);
    format!(
        "<a:r>{a} dirty=\"0\"><a:solidFill>{clr}</a:solidFill>\
         <a:latin typeface=\"{f}\"/><a:ea typeface=\"{f}\"/><a:cs typeface=\"{f}\"/></a:rPr>\
         <a:t>{text}</a:t></a:r>"
    )
}

fn char_ref(glyph: &str) -> String {
    glyph
        .chars()
        .map(|c| format!("&#x{:x};", c as u32))
        .collect()
}

pub fn para_xml(p: &TextPara) -> String {
    let first = p.runs.first();
    let size = first.map_or(DEFAULT_SIZE, |r| r.size);
    let font = first.map_or_else(
        || FALLBACK_FONT.to_string(),
        |r| sanitize_font(&r.font, FALLBACK_FONT),
    );
    let algn = match p.align.as_deref() {
        Some("center") => " algn=\"ctr\"",
        Some("right") => " algn=\"r\"",
        _ => " algn=\"l\"",
    };
    let mar_l = emu(p.indent.max(0.0));
    let ln_spc = centipoints(p.line_height.max(0.0));
    let spc_bef = centipoints(p.space_before.max(0.0));
    let spacing = format!(
        "<a:lnSpc><a:spcPts val=\"{ln_spc}\"/></a:lnSpc><a:spcBef><a:spcPts val=\"{spc_bef}\"/></a:spcBef>"
    );
    let mut runs = String::new();
    let ppr = match &p.marker {
        None => format!("<a:pPr marL=\"{mar_l}\" indent=\"0\"{algn}>{spacing}<a:buNone/></a:pPr>"),
        Some(m) => {
            let hang = emu(m.hang.max(0.0));
            match m.kind {
                MarkerKind::Bullet => {
                    let clr = srgb(&m.color, 1.0);
                    let f = escape_xml(&font);
                    let glyph = char_ref(&m.text);
                    format!(
                        "<a:pPr marL=\"{mar_l}\" indent=\"-{hang}\"{algn}>{spacing}\
                         <a:buClr>{clr}</a:buClr><a:buSzPct val=\"100000\"/>\
                         <a:buFont typeface=\"{f}\"/><a:buChar char=\"{glyph}\"/></a:pPr>"
                    )
                }
                MarkerKind::Number => {
                    runs.push_str(&run_xml(&TextRun {
                        text: format!("{}\t", m.text),
                        size,
                        color: m.color.clone(),
                        font: font.clone(),
                        bold: false,
                        italic: false,
                        underline: false,
                        sup: false,
                        tracking: 0.0,
                    }));
                    format!(
                        "<a:pPr marL=\"{mar_l}\" indent=\"-{hang}\"{algn}>{spacing}<a:buNone/>\
                         <a:tabLst><a:tab pos=\"{mar_l}\" algn=\"l\"/></a:tabLst></a:pPr>"
                    )
                }
            }
        }
    };
    for r in &p.runs {
        runs.push_str(&run_xml(r));
    }
    let end_sz = centipoints(size);
    format!("<a:p>{ppr}{runs}<a:endParaRPr sz=\"{end_sz}\" dirty=\"0\"/></a:p>")
}

fn paras_xml(paras: &[TextPara]) -> String {
    if paras.is_empty() {
        return "<a:p><a:endParaRPr dirty=\"0\"/></a:p>".to_string();
    }
    paras.iter().map(para_xml).collect()
}

fn nv_sp(id: usize, name: &str) -> String {
    let escaped = escape_xml(name);
    format!("<p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{escaped}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>")
}

pub fn text_box(id: usize, name: &str, f: &TextFrame) -> String {
    let area = Area::new(f.x, f.y, f.w, f.h);
    let anchor = match f.anchor.as_deref() {
        Some("middle") => "ctr",
        Some("bottom") => "b",
        _ => "t",
    };
    let nv = nv_sp(id, name);
    let xf = xfrm(area);
    let paras = paras_xml(&f.paras);
    format!(
        "<p:sp>{nv}<p:spPr>{xf}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/>\
         <a:ln><a:noFill/></a:ln></p:spPr>\
         <p:txBody><a:bodyPr wrap=\"square\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" \
         rtlCol=\"0\" spcFirstLastPara=\"1\" anchor=\"{anchor}\"><a:noAutofit/></a:bodyPr>\
         <a:lstStyle/>{paras}</p:txBody></p:sp>"
    )
}

pub fn shape(id: usize, name: &str, f: &ShapeFrame) -> String {
    let area = Area::new(f.x, f.y, f.w, f.h);
    let nv = nv_sp(id, name);
    let xf = xfrm(area);
    let geom = prst_geom(f.radius, area);
    let fill = shape_fill(f);
    format!("<p:sp>{nv}<p:spPr>{xf}{geom}{fill}<a:ln><a:noFill/></a:ln></p:spPr></p:sp>")
}

pub fn placeholder(id: usize, name: &str, area: Area, alt: Option<&str>) -> String {
    let text = alt
        .filter(|a| !a.trim().is_empty())
        .map_or(String::new(), |a| {
            let run = run_xml(&TextRun {
                text: a.to_string(),
                size: 14.0,
                color: "#808080".into(),
                font: FALLBACK_FONT.into(),
                bold: false,
                italic: false,
                underline: false,
                sup: false,
                tracking: 0.0,
            });
            format!(
                "<a:p><a:pPr algn=\"ctr\"><a:buNone/></a:pPr>{run}<a:endParaRPr sz=\"1400\" dirty=\"0\"/></a:p>"
            )
        });
    let body = if text.is_empty() {
        "<a:p><a:endParaRPr dirty=\"0\"/></a:p>".to_string()
    } else {
        text
    };
    let nv = nv_sp(id, name);
    let xf = xfrm(area);
    let fill = srgb("#808080", 0.15);
    format!(
        "<p:sp>{nv}<p:spPr>{xf}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>\
         <a:solidFill>{fill}</a:solidFill>\
         <a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"808080\"/></a:solidFill>\
         <a:prstDash val=\"dash\"/></a:ln></p:spPr>\
         <p:txBody><a:bodyPr wrap=\"square\" anchor=\"ctr\"><a:noAutofit/></a:bodyPr><a:lstStyle/>{body}</p:txBody></p:sp>"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Crop {
    pub l: i64,
    pub t: i64,
    pub r: i64,
    pub b: i64,
}

pub fn picture(id: usize, name: &str, area: Area, rid: usize, crop: Crop, radius: f32) -> String {
    let escaped = escape_xml(name);
    let xf = xfrm(area);
    let geom = prst_geom(radius, area);
    format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"{escaped}\"/>\
         <p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr>\
         <p:blipFill><a:blip r:embed=\"rId{rid}\"/>\
         <a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
         <p:spPr>{xf}{geom}</p:spPr></p:pic>",
        crop.l, crop.t, crop.r, crop.b
    )
}

pub fn table(id: usize, name: &str, f: &TableFrame) -> String {
    let widest = f.rows.iter().map(Vec::len).max().unwrap_or(0);
    let cols = f.col_widths.len().max(widest).max(1);
    let given: f32 = f.col_widths.iter().sum();
    let missing = cols - f.col_widths.len();
    let filler = if missing > 0 {
        (f.w - given).max(0.0) / missing as f32
    } else {
        0.0
    };
    let grid: String = (0..cols)
        .map(|i| {
            let w = emu(*f.col_widths.get(i).unwrap_or(&filler));
            format!("<a:gridCol w=\"{w}\"/>")
        })
        .collect();

    let border_clr = srgb(&f.border, 1.0);
    let ln = |tag: &str| {
        format!(
            "<a:ln{tag} w=\"{TABLE_BORDER_EMU}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\">\
             <a:solidFill>{border_clr}</a:solidFill><a:prstDash val=\"solid\"/><a:round/>\
             <a:headEnd type=\"none\" w=\"med\" len=\"med\"/><a:tailEnd type=\"none\" w=\"med\" len=\"med\"/></a:ln{tag}>"
        )
    };
    let borders = format!("{}{}{}{}", ln("L"), ln("R"), ln("T"), ln("B"));
    let pad = emu(f.padding.max(0.0));

    let body: String = f
        .rows
        .iter()
        .enumerate()
        .map(|(ri, row)| {
            let cells: String = (0..cols)
                .map(|ci| {
                    let (paras, fill) = match row.get(ci) {
                        Some(c) => (paras_xml(&c.paras), c.fill.as_str()),
                        None => (paras_xml(&[]), "#ffffff"),
                    };
                    let fill_clr = srgb(fill, 1.0);
                    format!(
                        "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>{paras}</a:txBody>\
                         <a:tcPr marL=\"{pad}\" marR=\"{pad}\" marT=\"{pad}\" marB=\"{pad}\" anchor=\"t\">\
                         {borders}<a:solidFill>{fill_clr}</a:solidFill></a:tcPr></a:tc>"
                    )
                })
                .collect();
            let rh = emu(*f.row_heights.get(ri).unwrap_or(&0.0));
            format!("<a:tr h=\"{rh}\">{cells}</a:tr>")
        })
        .collect();

    let escaped = escape_xml(name);
    format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{escaped}\"/>\
         <p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/>\
         </p:nvGraphicFramePr>\
         <p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></p:xfrm>\
         <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\">\
         <a:tbl><a:tblPr/><a:tblGrid>{grid}</a:tblGrid>{body}</a:tbl></a:graphicData></a:graphic>\
         </p:graphicFrame>",
        emu(f.x),
        emu(f.y),
        emu(f.w.max(0.0)),
        emu(f.h.max(0.0))
    )
}
