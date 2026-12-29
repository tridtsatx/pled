//! Visual + functional audit tests for transcript, markdown, code/diff widgets, and composer.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{Context, Entity, Render, Window, div, px, size};
use pled_harness_app::at_complete::AtCandidate;
use pled_harness_app::state::{
    BackgroundKind, BackgroundOutcome, BackgroundResult, Cell, CellKind,
};
use pled_harness_i18n::t;
use pled_harness_types::files::FileKind;
use pled_harness_types::path_read::{PathKind, PathStat};
use pled_harness_types::time::now_ms;
use pled_harness_types::transcript::ToolStatus;
use pled_harness_types::{
    AgentId, CallId, FileRef, ImageRef, TaskOutcome, TaskStatus, ToastLevel, TranscriptItem,
    TranscriptKind,
};

use crate::app::{TaskTail, TaskTailState};
use crate::composer::Composer;
use crate::theme::{ActiveTheme as _, ThemeMode};
use crate::transcript::TranscriptView;
use crate::transcript::cells::{
    render_background_result_cell, render_branch_button, render_notice_cell, render_user_cell,
    render_warn_block_cell,
};
use crate::transcript::link_strip::render_shot;
use crate::transcript::media_card::render_media_card;
use crate::transcript::thumb_cache::{Thumb, ThumbCache, ThumbState};
use crate::transcript::thumbs::{decode_thumb, thumb_size};
use crate::transcript::thumbs_render::render_image_row;
use crate::transcript::tools::{
    BackgroundTaskMeta, ToolCallRow, ToolKind, ToolPatch, ToolRow, ToolRowStatus,
};
use crate::transcript::web_previews::PreviewState;
use crate::voice::VoiceUiState;
use crate::widgets::{Diff, DiffMode};

use super::{
    LocaleGuard, draw_and_save_in, new_headless, sample_app_model, sample_png_bytes, step_and_draw,
};

const SUBDIR: &str = "transcript_composer";

fn make_item(seq: u64, ts_ms: u64, kind: TranscriptKind) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::new("agt_main"),
        ts_ms,
        kind,
    }
}

fn split_diff_texts() -> (&'static str, &'static str) {
    let old = "\
line_01_context_alpha()
line_02_context_beta()
line_03_context_gamma()
let old_val = compute_something_with_a_very_long_identifier_name(alpha, beta, gamma);
line_05_context()
line_06_context()
line_07_context()
line_08_context()
line_09_context()
line_10_context()
line_11_context()
line_12_context()
line_13_context()
return Err(\"old error payload without_spaces_0123456789abcdefghijklmnopqrstuvwxyz\");
line_15_context()
line_16_context()
line_17_context()
";
    let new = "\
line_01_context_alpha()
line_02_context_beta()
line_03_context_gamma()
let new_val = compute_something_updated_with_a_very_long_identifier_name(alpha, beta, gamma, delta);
// Добавлен комментарий на русском языке для проверки кириллицы в Split diff
line_05_context()
line_06_context()
line_07_context()
line_08_context()
line_09_context()
line_10_context()
line_11_context()
line_12_context()
line_13_context()
return Ok(format!(\"new payload: {new_val} without_spaces_0123456789abcdefghijklmnopqrstuvwxyz\"));
line_15_context()
line_16_context()
line_17_context()
";
    (old, new)
}

fn populate_transcript_app(app: &mut crate::app::AppModel, cwd: &std::path::Path) {
    let now = now_ms();
    let report_path = cwd.join("report.pdf");
    let report_asked = "report.pdf".to_owned();
    let items = vec![
        make_item(
            1,
            now.saturating_sub(300_000),
            TranscriptKind::User {
                text: "Проверь поиск и историю сообщений в виртуальном списке".to_owned(),
            },
        ),
        make_item(
            2,
            now.saturating_sub(280_000),
            TranscriptKind::Assistant {
                text: "Начинаю аудит: проверка виртуального списка, поиска и карточек файлов."
                    .to_owned(),
                complete: true,
            },
        ),
        make_item(
            3,
            now.saturating_sub(240_000),
            TranscriptKind::User {
                text: "Загрузи отчёт и проверь ссылку https://example.com/very/long/path/to/documentation/page?foo=bar&baz=qux"
                    .to_owned(),
            },
        ),
        make_item(
            4,
            now.saturating_sub(220_000),
            TranscriptKind::Files {
                files: vec![
                    FileRef {
                        path: report_path.display().to_string(),
                        name: "report_q4_final_very_long_filename_для_проверки_обрезания.pdf"
                            .to_owned(),
                        size: 2_450_000,
                        kind: FileKind::Pdf,
                    },
                    FileRef {
                        path: cwd.join("src").display().to_string(),
                        name: "src".to_owned(),
                        size: 0,
                        kind: FileKind::Dir,
                    },
                ],
            },
        ),
        make_item(
            5,
            now.saturating_sub(200_000),
            TranscriptKind::ToolCall {
                call_id: CallId::new("call_search_1"),
                name: "grep".to_owned(),
                title: "Search".to_owned(),
                intent: None,
                status: ToolStatus::Ok,
                preview: "src/view.rs:42:pub struct TranscriptView".to_owned(),
                diff: None,
                duration_ms: Some(28),
                task: None,
            },
        ),
        make_item(
            6,
            now.saturating_sub(160_000),
            TranscriptKind::Assistant {
                text: format!(
                    "Готово! Сформирован файл [report.pdf](pled://{report_asked}) и ссылка https://example.com/very/long/path/to/documentation/page?query=visual_audit_test.\n\n\
                     Проверка поиска: найдено совпадение в нескольких сообщениях."
                ),
                complete: true,
            },
        ),
        make_item(
            7,
            now.saturating_sub(120_000),
            TranscriptKind::Notice {
                level: ToastLevel::Error,
                text: "Model `anthropic/claude-unknown-99` is not available on this provider. Check your configuration.".to_owned(),
            },
        ),
        make_item(
            8,
            now.saturating_sub(80_000),
            TranscriptKind::User {
                text: "Добавь ещё сообщений, чтобы список гарантированно прокручивался".to_owned(),
            },
        ),
        make_item(
            9,
            now.saturating_sub(60_000),
            TranscriptKind::Assistant {
                text: "Дополнительный ответ для проверки прокрутки, поиска и кнопки перехода вниз.\n\n\
                       Второй абзац содержит длинную строку `very_long_identifier_without_spaces_0123456789_abcdefghijklmnopqrstuvwxyz_END`."
                    .to_owned(),
                complete: true,
            },
        ),
        make_item(
            10,
            now.saturating_sub(40_000),
            TranscriptKind::User {
                text: "Ещё один ход для заполнения высоты виртуального списка".to_owned(),
            },
        ),
        make_item(
            11,
            now.saturating_sub(20_000),
            TranscriptKind::Assistant {
                text: "Последний ответ: поиск должен подсветить несколько карточек, а прокрутка вверх показать баннер загрузки истории.".to_owned(),
                complete: true,
            },
        ),
    ];

    app.core.session.transcript.reset(items, true);
    app.core.session.transcript.push_cell(Cell {
        id: (1u64 << 52) + 1,
        kind: CellKind::WarnBlock(
            "Обнаружена устаревшая версия демона (1.0.3)\nОбновите сервис командой pled update\nПодробнее: https://pled.dev/docs/upgrade-without-spaces-0123456789abcdefghijklmnopqrstuvwxyz"
                .to_owned(),
        ),
        version: 1,
        ts_ms: now.saturating_sub(15_000),
        stats: None,
        perm_explain: None,
    });
    app.core.session.transcript.push_cell(Cell {
        id: (1u64 << 52) + 2,
        kind: CellKind::BackgroundResult(BackgroundResult {
            kind: BackgroundKind::Task,
            label: "cargo test -p pled-harness-gui --lib visual_audit_very_long_target_name"
                .to_owned(),
            outcome: BackgroundOutcome::Completed,
            exit_code: Some(0),
            duration_ms: 14_200,
        }),
        version: 1,
        ts_ms: now.saturating_sub(10_000),
        stats: None,
        perm_explain: None,
    });
    app.core.session.turn_active = true;
    app.path_stats.land(
        vec![report_asked.clone()],
        vec![PathStat {
            asked: report_asked,
            path: report_path.display().to_string(),
            kind: PathKind::File,
            bytes: 2_450_000,
            entries: 0,
            entries_capped: false,
        }],
    );
}

struct TranscriptHost {
    view: Entity<TranscriptView>,
}

impl Render for TranscriptHost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .flex()
            .flex_col()
            .child(self.view.clone())
    }
}

#[test]
#[ignore]
fn audit_transcript_view_virtualized() {
    let _guard = LocaleGuard::set("ru");
    let tmp = tempfile::tempdir().expect("tempdir");
    let (mut app, _rt) = sample_app_model(&tmp);
    populate_transcript_app(&mut app, tmp.path());

    for (name, mode, w, h, scroll_top) in [
        (
            "transcript_view_ru_dark",
            ThemeMode::Dark,
            1000.0,
            760.0,
            false,
        ),
        (
            "transcript_view_light",
            ThemeMode::Light,
            1000.0,
            760.0,
            true,
        ),
        (
            "transcript_view_narrow_ru",
            ThemeMode::Dark,
            420.0,
            700.0,
            true,
        ),
    ] {
        let mut cx = new_headless(mode);
        let mut view_handle: Option<Entity<TranscriptView>> = None;
        let window = cx
            .open_window(size(px(w), px(h)), |window, cx| {
                let tv = cx.new(|cx| {
                    let mut v = TranscriptView::new(cx);
                    v.sync_from_app(&mut app, true, window, cx);
                    v
                });
                view_handle = Some(tv.clone());
                cx.new(|_| TranscriptHost { view: tv })
            })
            .expect("open transcript window")
            .into();

        step_and_draw(&mut cx, window, 64);

        let tv = view_handle.expect("view handle");
        cx.update_window(window, |_, window, cx| {
            tv.update(cx, |v, cx| {
                v.open_find(window, cx);
                v.set_find_query_for_test("поиск", window, cx);
                if scroll_top {
                    v.scroll_to_top(cx);
                    v.set_behind_tail_for_test(cx);
                }
            });
        })
        .expect("open find");
        step_and_draw(&mut cx, window, 64);
        draw_and_save_in(&mut cx, window, SUBDIR, name);
    }
}

struct EdgeCellsBoard {
    narrow: bool,
    thumbs: Vec<(ImageRef, ThumbState)>,
}

impl Render for EdgeCellsBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let now = now_ms();
        let images: Vec<ImageRef> = self.thumbs.iter().map(|(r, _)| r.clone()).collect();
        let states: Vec<ThumbState> = self.thumbs.iter().map(|(_, s)| s.clone()).collect();
        let image_row = render_image_row(42, &images, &states, Rc::new(|_, _, _| {}), &theme);
        let file_refs = vec![
            FileRef {
                path: "/home/hadvart/Documents/zed/codeapp/very_long_filename_without_spaces_0123456789_report_q4.pdf".to_owned(),
                name: "very_long_filename_without_spaces_0123456789_report_q4.pdf".to_owned(),
                size: 3_482_100,
                kind: FileKind::Pdf,
            },
            FileRef {
                path: "/home/hadvart/Documents/zed/codeapp/notes.docx".to_owned(),
                name: "Заметки по архитектуре проекта.docx".to_owned(),
                size: 42_500,
                kind: FileKind::Docx,
            },
        ];
        let file_row = crate::files::attach_chip::render_file_row(42, &file_refs, None, &theme);
        let branch_controls = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .min_w_0()
            .gap(theme.spacing.s4)
            .child(render_branch_button(
                ("edge-b-from", 42),
                t!("transcript-branch-from-here"),
                |_, _| {},
                cx,
            ))
            .child(render_branch_button(
                ("edge-b-edit", 42),
                t!("transcript-branch-before-edit"),
                |_, _| {},
                cx,
            ))
            .into_any_element();
        let user_bubble = render_user_cell(
            42,
            5,
            "Проверь все вложенные скриншоты, файлы и кнопки ветвления в узком окне 360px с русской локалью и длинным_токеном_без_пробелов_0123456789abcdef.",
            None,
            now.saturating_sub(90_000),
            Some(image_row),
            Some(file_row),
            Some(branch_controls),
            now,
            cx,
        );

        let notice_info = render_notice_cell(
            1,
            ToastLevel::Info,
            "Сессия восстановлена из локального снимка (12 сообщений).",
            None,
            None,
            false,
            |_, _| {},
            |_, _| {},
            |_, _| {},
            cx,
        );
        let notice_warn = render_notice_cell(
            2,
            ToastLevel::Warn,
            "Достигнут лимит контекстного окна; старые сообщения будут сжаты.",
            None,
            Some(
                "context_tokens=198400 max=200000 detail_without_spaces_0123456789abcdefghijklmnopqrstuvwxyz_0123456789",
            ),
            true,
            |_, _| {},
            |_, _| {},
            |_, _| {},
            cx,
        );
        let notice_error_model = render_notice_cell(
            3,
            ToastLevel::Error,
            "model_not_found: anthropic/claude-opus-missing-99 — ErrorTrace:HTTP_503_upstream_gateway_timeout_without_spaces_0123456789abcdefghijklmnopqrstuvwxyz",
            None,
            Some(
                "Raw JSON: {\"error\":{\"code\":\"model_not_found\",\"message\":\"unknown model id\"}}",
            ),
            false,
            |_, _| {},
            |_, _| {},
            |_, _| {},
            cx,
        );
        let warn_block = render_warn_block_cell(
            10,
            "Старая сборка демона 1.0.2\nОбновите командой: pled update --force\nhttps://example.com/long_unbreakable_release_notes_path_0123456789abcdefghijklmnopqrstuvwxyz",
            |_, _| {},
            cx,
        );
        let bg_done = render_background_result_cell(
            20,
            &BackgroundResult {
                kind: BackgroundKind::Task,
                label: "cargo test -p pled-harness-daemon --test upload_e2e_very_long_name"
                    .to_owned(),
                outcome: BackgroundOutcome::Completed,
                exit_code: Some(0),
                duration_ms: 8_420,
            },
            cx,
        );
        let bg_fail = render_background_result_cell(
            21,
            &BackgroundResult {
                kind: BackgroundKind::Task,
                label: "pytest tests/integration/test_streaming_parser_with_long_name.py"
                    .to_owned(),
                outcome: BackgroundOutcome::Failed,
                exit_code: Some(2),
                duration_ms: 3_100,
            },
            cx,
        );
        let bg_killed = render_background_result_cell(
            22,
            &BackgroundResult {
                kind: BackgroundKind::Agent,
                label: "audit-overlay-subagent".to_owned(),
                outcome: BackgroundOutcome::Killed,
                exit_code: None,
                duration_ms: 42_000,
            },
            cx,
        );

        let shot_loading = render_shot(
            0,
            "https://example.com".to_owned(),
            PreviewState::Shooting,
            (320.0, 120.0),
            &theme,
        );
        let shot_failed = render_shot(
            1,
            "https://example.com".to_owned(),
            PreviewState::Failed(
                "ERR_CONNECTION_REFUSED_very_long_diagnostic_token_0123456789abcdef".into(),
            ),
            (320.0, 120.0),
            &theme,
        );

        div()
            .id("edge-cells-scroll")
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .overflow_y_scroll()
            .p(if self.narrow {
                theme.spacing.s8
            } else {
                theme.spacing.s20
            })
            .flex()
            .flex_col()
            .gap(theme.spacing.s12)
            .child(user_bubble)
            .child(notice_info)
            .child(notice_warn)
            .child(notice_error_model)
            .child(warn_block)
            .child(bg_done)
            .child(bg_fail)
            .child(bg_killed)
            .child(shot_loading)
            .child(shot_failed)
    }
}

#[test]
#[ignore]
fn audit_edge_cells() {
    let _guard = LocaleGuard::set("ru");
    let png_a = sample_png_bytes(62, 150, 220);
    let png_b = sample_png_bytes(220, 90, 82);
    let (tw, th) = thumb_size(Some(160), Some(100));
    let render_a = decode_thumb(&png_a, tw, th)
        .and_then(|d| d.into_render_image())
        .expect("decode thumb a");
    let render_b = decode_thumb(&png_b, tw, th)
        .and_then(|d| d.into_render_image())
        .expect("decode thumb b");

    let make_thumbs = || {
        vec![
            (
                ImageRef {
                    hash: "aaa111".to_owned(),
                    mime: "image/png".to_owned(),
                    width: Some(160),
                    height: Some(100),
                    name: Some("screenshot_alpha.png".to_owned()),
                },
                ThumbState::Ready(Thumb {
                    image: render_a.clone(),
                    file_bytes: png_a.len() as u64,
                }),
            ),
            (
                ImageRef {
                    hash: "bbb222".to_owned(),
                    mime: "image/png".to_owned(),
                    width: Some(160),
                    height: Some(100),
                    name: Some("screenshot_beta.png".to_owned()),
                },
                ThumbState::Ready(Thumb {
                    image: render_b.clone(),
                    file_bytes: png_b.len() as u64,
                }),
            ),
            (
                ImageRef {
                    hash: "ccc333".to_owned(),
                    mime: "image/png".to_owned(),
                    width: Some(160),
                    height: Some(100),
                    name: Some("decoding.png".to_owned()),
                },
                ThumbState::Loading,
            ),
            (
                ImageRef {
                    hash: "ddd444".to_owned(),
                    mime: "image/png".to_owned(),
                    width: Some(160),
                    height: Some(100),
                    name: Some("evicted_image_very_long_name_for_chip.png".to_owned()),
                },
                ThumbState::Missing,
            ),
        ]
    };

    for (name, mode, w, h, narrow) in [
        ("edge_cells_dark", ThemeMode::Dark, 900.0, 1080.0, false),
        ("edge_cells_light", ThemeMode::Light, 900.0, 1080.0, false),
        ("edge_cells_narrow_ru", ThemeMode::Dark, 360.0, 1520.0, true),
    ] {
        let mut cx = new_headless(mode);
        let thumbs = make_thumbs();
        let window = cx
            .open_window(size(px(w), px(h)), |_, cx| {
                cx.new(|_| EdgeCellsBoard { narrow, thumbs })
            })
            .expect("open edge cells")
            .into();
        draw_and_save_in(&mut cx, window, SUBDIR, name);
    }
}

struct MediaCardBoard {
    narrow: bool,
    real_img_path: PathBuf,
    thumbs: Entity<ThumbCache>,
}

impl Render for MediaCardBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let img_running = ToolCallRow::new("m1", "generate_image", ToolRowStatus::Running)
            .kind(ToolKind::Other)
            .title(t!("transcript-tool-title-generate-image"))
            .summary("A calm snowy mountain lake at sunrise with pine reflections and soft mist")
            .output("Generated 1 image via openai/gpt-image-1");
        let img_done = ToolCallRow::new("m2", "generate_image", ToolRowStatus::Ok)
            .kind(ToolKind::Other)
            .title(t!("transcript-tool-title-generate-image"))
            .output(format!(
                "Generated 2 images via openai/gpt-image-1 (1024x1024, 1450ms, $0.0800)\nSaved:\n- {}\n- /missing/remote_render_very_long_filename_0123456789.png\nRevised prompt: Сгенерировано изображение с мягким утренним светом и отражением гор в озере.",
                self.real_img_path.display()
            ));
        let vid_done = ToolCallRow::new("m3", "generate_video", ToolRowStatus::Ok)
            .kind(ToolKind::Other)
            .title(t!("transcript-tool-title-generate-video"))
            .output("Generated 1 video via openai/sora-2 (1280x720, 8s, 32000ms, $0.4500)\nSaved:\n- /remote/renders/cinematic_flythrough_very_long_clip_name_2026.mp4");

        let extras = crate::transcript::tools::ToolExtras {
            thumbs: self.thumbs.clone(),
            on_open_image: Rc::new(|_, _, _, _| {}),
            on_open_file: Some(Rc::new(|_, _, _| {})),
            on_expand: Rc::new(|_, _, _| {}),
        };

        let id1: gpui::ElementId = "mc1".into();
        let id2: gpui::ElementId = "mc2".into();
        let id3: gpui::ElementId = "mc3".into();
        let c1 = render_media_card(&id1, &img_running, false, false, Some(&extras), cx);
        let c2 = render_media_card(&id2, &img_done, false, false, Some(&extras), cx);
        let c3 = render_media_card(&id3, &vid_done, false, false, Some(&extras), cx);

        div()
            .id("media-card-scroll")
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .overflow_y_scroll()
            .p(if self.narrow {
                theme.spacing.s8
            } else {
                theme.spacing.s20
            })
            .flex()
            .flex_col()
            .gap(theme.spacing.s16)
            .children(c1)
            .children(c2)
            .children(c3)
    }
}

#[test]
#[ignore]
fn audit_media_cards() {
    let _guard = LocaleGuard::set("ru");
    let tmp = tempfile::tempdir().expect("tempdir");
    let img_path = tmp.path().join("generated_preview.png");
    std::fs::write(&img_path, sample_png_bytes(58, 165, 190)).expect("write png");

    for (name, mode, w, h, narrow) in [
        ("media_card_dark", ThemeMode::Dark, 860.0, 740.0, false),
        ("media_card_narrow_ru", ThemeMode::Dark, 360.0, 880.0, true),
    ] {
        let mut cx = new_headless(mode);
        let path_clone = img_path.clone();
        let window = cx
            .open_window(size(px(w), px(h)), |_, cx| {
                let thumbs = cx.new(|_| ThumbCache::default());
                cx.new(|_| MediaCardBoard {
                    narrow,
                    real_img_path: path_clone,
                    thumbs,
                })
            })
            .expect("open media card")
            .into();
        draw_and_save_in(&mut cx, window, SUBDIR, name);
    }
}

struct DiffSplitBoard {
    narrow: bool,
}

impl Render for DiffSplitBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (old, new) = split_diff_texts();
        let diff = Diff::from_texts("audit-diff-split", old, new)
            .mode(DiffMode::Split)
            .file_path("crates/pled-harness-gui/src/widgets/diff_render.rs")
            .context_radius(2)
            .max_height(px(420.0));
        div()
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .p(if self.narrow {
                theme.spacing.s8
            } else {
                theme.spacing.s20
            })
            .flex()
            .flex_col()
            .gap(theme.spacing.s12)
            .child(diff)
    }
}

#[test]
#[ignore]
fn audit_diff_split() {
    for (name, mode, w, h, narrow) in [
        (
            "diff_split_dark_1100",
            ThemeMode::Dark,
            1100.0,
            520.0,
            false,
        ),
        (
            "diff_split_light_1100",
            ThemeMode::Light,
            1100.0,
            520.0,
            false,
        ),
        ("diff_split_narrow_480", ThemeMode::Dark, 480.0, 560.0, true),
    ] {
        let mut cx = new_headless(mode);
        let window = cx
            .open_window(size(px(w), px(h)), |_, cx| {
                cx.new(|_| DiffSplitBoard { narrow })
            })
            .expect("open diff split")
            .into();
        draw_and_save_in(&mut cx, window, SUBDIR, name);
    }
}

struct NonBashToolRowsBoard {
    narrow: bool,
}

impl Render for NonBashToolRowsBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();

        let edit_row = ToolRow::new(
            "t-edit",
            ToolCallRow::new("c_edit", "edit", ToolRowStatus::Ok)
                .summary("crates/pled-harness-gui/src/widgets/diff_render.rs")
                .duration_ms(140)
                .diff_stats(3, 2)
                .patches(vec![ToolPatch {
                    path: "crates/pled-harness-gui/src/widgets/diff_render.rs".to_owned(),
                    before: Some("let old_value = 1;\nlet keep = true;\nlet drop_me = \"old\";\n".to_owned()),
                    after: Some("let new_value = 42;\nlet keep = true;\nlet added_line = \"обновлённое значение без_пробелов_0123456789\";\n".to_owned()),
                    diff_stats: Some((2, 2)),
                    truncated: false,
                    binary: false,
                }]),
        )
        .open(true);

        let write_row = ToolRow::new(
            "t-write",
            ToolCallRow::new("c_write", "write", ToolRowStatus::Ok)
                .summary("crates/pled-harness-gui/src/transcript/new_helper.rs")
                .is_new_file(true)
                .duration_ms(85)
                .diff_stats(4, 0)
                .patches(vec![ToolPatch {
                    path: "crates/pled-harness-gui/src/transcript/new_helper.rs".to_owned(),
                    before: None,
                    after: Some("//! New helper module\npub fn check_wrap() -> &'static str {\n    \"very_long_string_without_spaces_0123456789abcdefghijklmnopqrstuvwxyz\"\n}\n".to_owned()),
                    diff_stats: Some((4, 0)),
                    truncated: false,
                    binary: false,
                }]),
        )
        .open(true);

        let search_row = ToolRow::new(
            "t-search",
            ToolCallRow::new("c_search", "grep", ToolRowStatus::Ok)
                .summary("render_footer")
                .duration_ms(42)
                .output(
                    "crates/pled-harness-gui/src/composer/footer.rs:54:pub(super) fn render_footer(\n\
                     crates/pled-harness-gui/src/composer/footer.rs:62:pub(super) fn render_footer_div(\n\
                     crates/pled-harness-gui/src/composer/mod.rs:652:let footer = render_footer(",
                ),
        )
        .open(true);

        let web_fetch = ToolRow::new(
            "t-web",
            ToolCallRow::new("c_web", "webfetch", ToolRowStatus::Ok)
                .summary("https://docs.rs/gpui/latest/gpui/struct.ListState.html")
                .duration_ms(620)
                .output("HTTP 200 OK — Fetched 18.4 KB of documentation text.\nvery_long_url_token_without_spaces_0123456789abcdefghijklmnopqrstuvwxyz_END"),
        )
        .open(true);

        let mut bg_live = BackgroundTaskMeta::new("tsk_live42");
        bg_live.live = true;
        bg_live.progress_percent = Some(64);
        bg_live.progress_label = Some("64% · 12/19".to_owned());
        let bg_live_row = ToolRow::new(
            "t-bg-live",
            ToolCallRow::new("c_bg_live", "bash", ToolRowStatus::Backgrounded)
                .command("cargo build --workspace --release")
                .background_task(bg_live),
        )
        .open(true)
        .on_open_task(|_, _, _| {});

        let mut bg_done = BackgroundTaskMeta::new("tsk_done99");
        bg_done.outcome = Some(TaskOutcome {
            status: TaskStatus::Failed,
            exit_code: Some(1),
            timed_out: false,
        });
        bg_done.tail = Some(TaskTailState::Loaded(TaskTail {
            text: "Running integration tests...\n{\"status\":\"failed\",\"suite\":\"upload_e2e\",\"reason\":\"timeout_without_spaces_0123456789abcdef\"}\nProcess exited with code 1".to_owned(),
            cut: true,
        }));
        let bg_done_row = ToolRow::new(
            "t-bg-done",
            ToolCallRow::new("c_bg_done", "bash", ToolRowStatus::Backgrounded)
                .command("cargo test --test upload_e2e_tests")
                .background_task(bg_done),
        )
        .open(true)
        .on_open_task(|_, _, _| {});

        let denied_row = ToolRow::new(
            "t-denied",
            ToolCallRow::new("c_denied", "bash", ToolRowStatus::Denied)
                .command("rm -rf /tmp/important_dir_with_long_name")
                .output("Permission denied by user rule"),
        )
        .open(true);

        let raw_row = ToolRow::new(
            "t-raw",
            ToolCallRow::new("c_raw", "grep", ToolRowStatus::Ok)
                .summary("render_footer (raw mode)")
                .duration_ms(38)
                .cwd("/home/hadvart/Documents/zed/codeapp")
                .output(
                    "{\"tool\":\"grep\",\"matches\":[{\"file\":\"footer.rs\",\"line\":54,\"text\":\"very_long_raw_output_line_without_spaces_0123456789abcdefghijklmnopqrstuvwxyz\"}]}",
                ),
        )
        .open(true)
        .raw(true);

        div()
            .id("tool-rows-scroll")
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .overflow_y_scroll()
            .p(if self.narrow {
                theme.spacing.s8
            } else {
                theme.spacing.s20
            })
            .flex()
            .flex_col()
            .gap(theme.spacing.s12)
            .child(edit_row)
            .child(write_row)
            .child(search_row)
            .child(web_fetch)
            .child(bg_live_row)
            .child(bg_done_row)
            .child(denied_row)
            .child(raw_row)
    }
}

#[test]
#[ignore]
fn audit_non_bash_tool_rows() {
    let _guard = LocaleGuard::set("ru");
    for (name, mode, w, h, narrow) in [
        ("tool_rows_dark", ThemeMode::Dark, 960.0, 1740.0, false),
        (
            "tool_rows_narrow_ru_360",
            ThemeMode::Dark,
            360.0,
            1980.0,
            true,
        ),
    ] {
        let mut cx = new_headless(mode);
        let window = cx
            .open_window(size(px(w), px(h)), |_, cx| {
                cx.new(|_| NonBashToolRowsBoard { narrow })
            })
            .expect("open tool rows")
            .into();
        draw_and_save_in(&mut cx, window, SUBDIR, name);
    }
}

struct SingleComposerBoard {
    composer: Entity<Composer>,
    pad: f32,
}

impl Render for SingleComposerBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .size_full()
            .bg(theme.bg)
            .p(px(self.pad))
            .flex()
            .flex_col()
            .justify_end()
            .child(self.composer.clone())
    }
}

struct MultiComposerBoard {
    composers: Vec<Entity<Composer>>,
    pad: f32,
}

impl Render for MultiComposerBoard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .id("multi-composer-scroll")
            .size_full()
            .bg(theme.bg)
            .overflow_y_scroll()
            .p(px(self.pad))
            .flex()
            .flex_col()
            .gap(theme.spacing.s8)
            .children(self.composers.clone())
    }
}

fn new_base_composer(window: &mut Window, cx: &mut gpui::App) -> Entity<Composer> {
    cx.new(|cx| {
        let mut c = Composer::new(window, cx);
        c.set_model_label("Sonnet 4.6", cx);
        c.set_effort_label("High", cx);
        c.set_mode_label("Auto", cx);
        c
    })
}

#[test]
#[ignore]
fn audit_composer_states() {
    let _guard = LocaleGuard::set("ru");

    // 1. Slash command popup open
    {
        let mut cx = new_headless(ThemeMode::Dark);
        let mut comp_h = None;
        let window = cx
            .open_window(size(px(860.0), px(520.0)), |window, cx| {
                let c = new_base_composer(window, cx);
                comp_h = Some(c.clone());
                cx.new(|_| SingleComposerBoard {
                    composer: c,
                    pad: 12.0,
                })
            })
            .expect("open slash")
            .into();
        step_and_draw(&mut cx, window, 32);
        let c = comp_h.expect("comp");
        cx.update_window(window, |_, _, cx| {
            c.update(cx, |comp, cx| comp.set_text("/", cx));
        })
        .expect("set /");
        step_and_draw(&mut cx, window, 48);
        draw_and_save_in(&mut cx, window, SUBDIR, "composer_slash_popup_dark");
    }

    // 2. Mention (@) file-completion popup open
    {
        let mut cx = new_headless(ThemeMode::Dark);
        let mut comp_h = None;
        let window = cx
            .open_window(size(px(860.0), px(520.0)), |window, cx| {
                let c = new_base_composer(window, cx);
                c.update(cx, |comp, cx| {
                    comp.set_file_candidates(
                        vec![
                            AtCandidate {
                                path: "crates/pled-harness-gui/src/composer/footer.rs"
                                    .to_owned(),
                                is_dir: false,
                            },
                            AtCandidate {
                                path: "crates/pled-harness-gui/src/composer/menus.rs"
                                    .to_owned(),
                                is_dir: false,
                            },
                            AtCandidate {
                                path: "crates/pled-harness-gui/src/transcript/very_long_subdirectory_name/".to_owned(),
                                is_dir: true,
                            },
                            AtCandidate {
                                path: "crates/pled-harness-gui/src/widgets/diff_render.rs"
                                    .to_owned(),
                                is_dir: false,
                            },
                        ],
                        cx,
                    );
                    comp.set_changed_files(
                        HashSet::from([
                            "crates/pled-harness-gui/src/composer/footer.rs".to_owned(),
                        ]),
                        cx,
                    );
                });
                comp_h = Some(c.clone());
                cx.new(|_| SingleComposerBoard {
                    composer: c,
                    pad: 12.0,
                })
            })
            .expect("open mention")
            .into();
        step_and_draw(&mut cx, window, 32);
        let c = comp_h.expect("comp");
        cx.update_window(window, |_, _, cx| {
            c.update(cx, |comp, cx| comp.set_text("Проверь @foot", cx));
        })
        .expect("set @foot");
        step_and_draw(&mut cx, window, 48);
        draw_and_save_in(&mut cx, window, SUBDIR, "composer_mention_popup_dark");
    }

    // 3. Shell mode (!) + hints + voice states stacked desktop
    {
        let mut cx = new_headless(ThemeMode::Dark);
        let window = cx
            .open_window(size(px(860.0), px(780.0)), |window, cx| {
                let shell_c = new_base_composer(window, cx);
                shell_c.update(cx, |c, cx| c.set_text("!cargo test --workspace", cx));

                let rec_c = new_base_composer(window, cx);
                rec_c.update(cx, |c, cx| {
                    c.set_voice_state(
                        VoiceUiState::Recording {
                            elapsed_secs: 74,
                            live: true,
                            live_mode: true,
                            silence_progress: 0.62,
                            model: "whisper-1".to_owned(),
                            levels: vec![
                                0.15, 0.35, 0.72, 0.95, 0.55, 0.28, 0.80, 0.65, 0.42, 0.88, 0.50,
                                0.30,
                            ],
                        },
                        cx,
                    );
                });

                let conn_c = new_base_composer(window, cx);
                conn_c.update(cx, |c, cx| {
                    c.set_voice_state(VoiceUiState::Connecting, cx);
                });

                let trans_c = new_base_composer(window, cx);
                trans_c.update(cx, |c, cx| {
                    c.set_voice_state(
                        VoiceUiState::Transcribing {
                            model: "whisper-1".to_owned(),
                        },
                        cx,
                    );
                });

                let esc_c = new_base_composer(window, cx);
                esc_c.update(cx, |c, cx| {
                    c.set_busy(true, cx);
                    c.set_esc_armed(true, cx);
                });

                let ctrl_c = new_base_composer(window, cx);
                ctrl_c.update(cx, |c, cx| {
                    c.set_busy(true, cx);
                    c.set_queued_steers(vec!["Отложенное сообщение в очереди".into()], cx);
                    c.send_queued_now(cx);
                });

                cx.new(|_| MultiComposerBoard {
                    composers: vec![shell_c, rec_c, conn_c, trans_c, esc_c, ctrl_c],
                    pad: 8.0,
                })
            })
            .expect("open voice+hints")
            .into();
        draw_and_save_in(&mut cx, window, SUBDIR, "composer_voice_hints_dark");
    }

    // 4. Narrow 340px busy footer + voice states in Russian locale
    for (name, mode) in [
        ("composer_busy_ru_340", ThemeMode::Dark),
        ("composer_busy_light_340", ThemeMode::Light),
    ] {
        let mut cx = new_headless(mode);
        let window = cx
            .open_window(size(px(340.0), px(1020.0)), |window, cx| {
                let busy_c = new_base_composer(window, cx);
                busy_c.update(cx, |c, cx| {
                    c.set_busy(true, cx);
                    c.set_queued_steers(vec!["Убедись, что кнопки не обрезаются".into()], cx);
                    c.set_text("Срочная правка", cx);
                });

                let rec_c = new_base_composer(window, cx);
                rec_c.update(cx, |c, cx| {
                    c.set_busy(true, cx);
                    c.set_text("Голос", cx);
                    c.set_voice_state(
                        VoiceUiState::Recording {
                            elapsed_secs: 12,
                            live: true,
                            live_mode: true,
                            silence_progress: 0.45,
                            model: "whisper-1".to_owned(),
                            levels: vec![0.2, 0.7, 0.9, 0.4, 0.6, 0.8],
                        },
                        cx,
                    );
                });

                let trans_c = new_base_composer(window, cx);
                trans_c.update(cx, |c, cx| {
                    c.set_voice_state(
                        VoiceUiState::Transcribing {
                            model: "whisper-1".to_owned(),
                        },
                        cx,
                    );
                });

                let esc_c = new_base_composer(window, cx);
                esc_c.update(cx, |c, cx| {
                    c.set_busy(true, cx);
                    c.set_esc_armed(true, cx);
                });

                let ctrl_c = new_base_composer(window, cx);
                ctrl_c.update(cx, |c, cx| {
                    c.set_busy(true, cx);
                    c.set_queued_steers(vec!["В очереди".into()], cx);
                    c.send_queued_now(cx);
                });

                cx.new(|_| MultiComposerBoard {
                    composers: vec![busy_c, rec_c, trans_c, esc_c, ctrl_c],
                    pad: 0.0,
                })
            })
            .expect("open busy 340")
            .into();
        draw_and_save_in(&mut cx, window, SUBDIR, name);
    }
}
