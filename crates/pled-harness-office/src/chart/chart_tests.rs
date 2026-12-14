use crate::ast::{Block, ChartSeries};

use super::{fmt_value, render_chart};

fn sample_chart(kind: &str) -> Block {
    Block::Chart {
        kind: kind.to_string(),
        title: Some("Выручка / Revenue".to_string()),
        labels: vec!["Q1".into(), "Q2".into(), "Q3".into(), "Q4".into()],
        series: vec![
            ChartSeries {
                name: "2025".into(),
                values: vec![3.0, 5.0, 2.0, 8.0],
            },
            ChartSeries {
                name: "2026".into(),
                values: vec![4.0, 6.0, 7.0, 5.0],
            },
        ],
    }
}

#[test]
fn every_chart_kind_renders_deterministically_to_png() {
    for kind in ["bar", "line", "area", "pie", "doughnut"] {
        let a = render_chart(&sample_chart(kind)).expect(kind);
        let b = render_chart(&sample_chart(kind)).expect(kind);
        assert_eq!(&a[..8], b"\x89PNG\r\n\x1a\n", "{kind} not a PNG");
        assert!(a.len() > 1000, "{kind} PNG too small");
        assert_eq!(a, b, "{kind} output must be byte-deterministic");
    }
}

#[test]
fn empty_pie_and_value_formatting() {
    let empty = Block::Chart {
        kind: "pie".into(),
        title: None,
        labels: vec![],
        series: vec![],
    };
    let png = render_chart(&empty).expect("empty pie renders");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(fmt_value(12_500.0), "12.5k");
    assert_eq!(fmt_value(1_500_000.0), "1.5M");
    assert_eq!(fmt_value(0.0), "0");
}
