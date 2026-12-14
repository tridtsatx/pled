use super::{Block, FigureEntry, Run, RunStyle, figure_entries};

fn para(text: &str) -> Block {
    Block::Paragraph {
        align: Some("center".into()),
        runs: vec![Run {
            text: text.into(),
            style: RunStyle::default(),
            footnote_id: None,
        }],
    }
}

fn numbers(children: &[Block]) -> Vec<String> {
    figure_entries(children)
        .into_iter()
        .map(|e| e.number)
        .collect()
}

#[test]
fn figure_caption_extraction_matches_docs_engine() {
    let children = vec![
        Block::Figures { title: None },
        para("Рисунок 1 – Схема стенда"),
        para("обычный абзац"),
        para("Рисунок А.2 – Пульт"),
    ];
    assert_eq!(
        figure_entries(&children),
        vec![
            FigureEntry {
                index: 1,
                number: "1".into(),
                text: "Рисунок 1 – Схема стенда".into(),
            },
            FigureEntry {
                index: 3,
                number: "А.2".into(),
                text: "Рисунок А.2 – Пульт".into(),
            },
        ]
    );
    assert!(figure_entries(&[para("Рисунок – определение")]).is_empty());
    assert!(figure_entries(&[para("Таблица 1 – Замеры")]).is_empty());
    assert_eq!(numbers(&[para("Рисунок\u{a0}2.3 — Схема")]), ["2.3"]);
}
