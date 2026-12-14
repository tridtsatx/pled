//! Cartesian charts (bar, line, area) and X-axis category label planner.
//!
//! Ported from plexify `apps/converter/src/chart.rs`.

use plotters::prelude::*;

use crate::ast::ChartSeries;
use crate::error::OfficeError;

use super::{
    Area, CAT_PT, GRID, MUTED, PAD, VALUE_PT, W, draw_header, ellipsize, fmt_value, line_h,
    put_text, series_color, text_style, text_top, text_w,
};

pub(crate) const MAX_ROTATED_STRIP: i32 = 118;

pub(crate) struct XPlan {
    pub kept: Vec<(usize, String)>,
    pub rotated: bool,
    pub strip: i32,
}

pub(crate) fn plan_x_labels(
    root: &Area<'_>,
    labels: &[String],
    n: usize,
    plot_w: i32,
    line_like: bool,
) -> Result<XPlan, OfficeError> {
    let style = text_style(CAT_PT, false, &MUTED);
    let texts: Vec<String> = (0..n)
        .map(|i| labels.get(i).cloned().unwrap_or_default())
        .collect();
    if n == 0 || texts.iter().all(String::is_empty) {
        return Ok(XPlan {
            kept: Vec::new(),
            rotated: false,
            strip: 12,
        });
    }
    let mut widest = 0;
    for t in &texts {
        widest = widest.max(text_w(root, t, &style)?);
    }
    let step = if line_like && n > 1 {
        plot_w as f64 / (n - 1) as f64
    } else {
        plot_w as f64 / n as f64
    }
    .max(1.0);
    let all = |texts: Vec<String>| (0..n).zip(texts).collect::<Vec<_>>();

    if (widest + 10) as f64 <= step {
        return Ok(XPlan {
            kept: all(texts),
            rotated: false,
            strip: line_h(CAT_PT) + 18,
        });
    }
    let column = line_h(CAT_PT) + 6;
    let cap = MAX_ROTATED_STRIP - 14;
    let mut rotated = Vec::with_capacity(n);
    let mut tallest = 0;
    for t in &texts {
        let t = ellipsize(root, t, &style, cap)?;
        tallest = tallest.max(text_w(root, &t, &style)?);
        rotated.push(t);
    }
    let strip = tallest + 14;
    if column as f64 <= step {
        return Ok(XPlan {
            kept: all(rotated),
            rotated: true,
            strip,
        });
    }
    let k = (column as f64 / step).ceil().max(2.0) as usize;
    let mut kept: Vec<(usize, String)> =
        (0..n).step_by(k).map(|i| (i, rotated[i].clone())).collect();
    if kept.last().map(|(i, _)| *i) != Some(n - 1) {
        if let Some((prev, _)) = kept.last()
            && ((n - 1 - prev) as f64) * step < column as f64
            && kept.len() > 1
        {
            kept.pop();
        }
        kept.push((n - 1, rotated[n - 1].clone()));
    }
    Ok(XPlan {
        kept,
        rotated: true,
        strip,
    })
}

fn value_range(series: &[ChartSeries]) -> (f64, f64) {
    let finite = || {
        series
            .iter()
            .flat_map(|s| s.values.iter().copied())
            .filter(|v| v.is_finite())
    };
    let vmax = finite().fold(f64::NEG_INFINITY, f64::max);
    let vmin = finite().fold(f64::INFINITY, f64::min);
    if !vmax.is_finite() || !vmin.is_finite() {
        return (0.0, 1.0);
    }
    let mut lo = vmin.min(0.0);
    let mut hi = vmax.max(0.0);
    if hi - lo <= 0.0 {
        hi = lo + 1.0;
    }
    let span = hi - lo;
    if vmax > 0.0 {
        hi += span * 0.1;
    }
    if vmin < 0.0 {
        lo -= span * 0.1;
    }
    (lo, hi)
}

fn x_at(i: usize, n: usize, line_like: bool) -> f64 {
    if line_like {
        if n <= 1 { 0.5 } else { i as f64 }
    } else {
        i as f64 + 0.5
    }
}

pub(crate) fn draw_xy(
    root: &Area<'_>,
    kind: &str,
    title: &str,
    labels: &[String],
    series: &[ChartSeries],
) -> Result<(), OfficeError> {
    let line_like = matches!(kind, "line" | "area");
    let n = labels
        .len()
        .max(series.iter().map(|s| s.values.len()).max().unwrap_or(0))
        .max(1);
    let (lo, hi) = value_range(series);

    let value_style = text_style(VALUE_PT, false, &MUTED);
    let mut gutter = 0;
    for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
        gutter = gutter.max(text_w(root, &fmt_value(lo + (hi - lo) * f), &value_style)?);
    }
    let gutter = (gutter + 14).clamp(34, 150);

    let legend: Vec<(String, RGBColor)> = if series.len() > 1 {
        series
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let name = if s.name.is_empty() {
                    format!("Series {}", i + 1)
                } else {
                    s.name.clone()
                };
                (name, series_color(i))
            })
            .collect()
    } else {
        Vec::new()
    };
    let header = draw_header(root, title, &legend)?;
    let plan = plan_x_labels(root, labels, n, W as i32 - 2 * PAD - gutter, line_like)?;

    let body = root.margin(header + 10, PAD, PAD, PAD);
    let x_hi = if line_like {
        (n as f64 - 1.0).max(1.0)
    } else {
        n as f64
    };
    let mut chart = ChartBuilder::on(&body)
        .margin(0)
        .x_label_area_size(plan.strip)
        .y_label_area_size(gutter)
        .build_cartesian_2d(0f64..x_hi, lo..hi)
        .map_err(|e| OfficeError::Render(format!("chart axes failed: {e}")))?;

    chart
        .configure_mesh()
        .disable_x_mesh()
        .y_max_light_lines(0)
        .light_line_style(TRANSPARENT)
        .bold_line_style(GRID.mix(0.35))
        .axis_style(GRID.mix(0.9))
        .y_labels(5)
        .label_style(value_style)
        .y_label_formatter(&|v: &f64| fmt_value(*v))
        .x_label_formatter(&|_: &f64| String::new())
        .set_tick_mark_size(LabelAreaPosition::Bottom, 0)
        .draw()
        .map_err(|e| OfficeError::Render(format!("chart mesh failed: {e}")))?;

    for (si, s) in series.iter().enumerate() {
        let c = series_color(si);
        let points = || {
            s.values
                .iter()
                .enumerate()
                .filter(|(_, v)| v.is_finite())
                .map(|(i, v)| (x_at(i, n, line_like), *v))
                .collect::<Vec<_>>()
        };
        match kind {
            "line" => {
                chart
                    .draw_series(LineSeries::new(points(), c.stroke_width(3)))
                    .map_err(|e| OfficeError::Render(format!("line series failed: {e}")))?;
            }
            "area" => {
                chart
                    .draw_series(
                        AreaSeries::new(points(), 0.0, c.mix(0.25)).border_style(c.stroke_width(3)),
                    )
                    .map_err(|e| OfficeError::Render(format!("area series failed: {e}")))?;
            }
            _ => {
                let group = series.len().max(1);
                let slot = 0.66 / group as f64;
                let gap = slot * 0.06;
                chart
                    .draw_series(
                        s.values
                            .iter()
                            .enumerate()
                            .filter(|(_, v)| v.is_finite())
                            .map(|(i, v)| {
                                let base = i as f64 + 0.5 - 0.33 + slot * si as f64;
                                Rectangle::new(
                                    [(base + gap, 0.0), (base + slot - gap, *v)],
                                    c.filled(),
                                )
                            }),
                    )
                    .map_err(|e| OfficeError::Render(format!("bar series failed: {e}")))?;
            }
        }
        if line_like && n <= 24 {
            chart
                .draw_series(points().into_iter().map(|p| Circle::new(p, 4, c.filled())))
                .map_err(|e| OfficeError::Render(format!("chart markers failed: {e}")))?;
        }
    }

    let plot = chart.plotting_area();
    let (_, y_range) = plot.get_pixel_range();
    let baseline = y_range.end;
    let style = text_style(CAT_PT, false, &MUTED);
    let rotated = style.clone().transform(FontTransform::Rotate90);
    for (i, text) in &plan.kept {
        if text.is_empty() {
            continue;
        }
        let cx = plot.map_coordinate(&(x_at(*i, n, line_like), lo)).0;
        if plan.rotated {
            let x = cx + (0.14 * CAT_PT).round() as i32;
            put_text(root, text, &rotated, (x, baseline + 8))?;
        } else {
            let w = text_w(root, text, &style)?;
            let x = (cx - w / 2).clamp(2, W as i32 - 2 - w);
            put_text(root, text, &style, (x, text_top(baseline + 11, CAT_PT)))?;
        }
    }
    Ok(())
}
