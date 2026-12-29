//! Headless WGPU visual audit suite split by domain so workers never collide.
//!
//! Run a single domain with:
//! ```text
//! PLED_VISUAL_AUDIT_DIR=/path/to/out \
//!   cargo test -p pled-harness-gui --lib visual_audit::<module> -- --ignored --nocapture --test-threads=1
//! ```

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{HeadlessAppContext, ImageFormat, Modifiers, MouseMoveEvent, PlatformInput, point, px};
use image::{ImageFormat as ImgFormat, Rgb, RgbImage};
use pled_harness_config::Paths;
use pled_harness_types::state::SessionMeta;
use pled_harness_types::time::now_ms;
use pled_harness_types::{Config, Effort, Mode, ModelRoute, SessionId, ToastLevel, UsageTotals};

use crate::app::AppModel;
use crate::composer::ComposerImage;
use crate::theme::{Theme, ThemeMode};
use crate::transcript::tools::{ToolCallRow, ToolGroup, ToolKind, ToolRowStatus};

mod core_tests;
mod overlays_tests;
mod rail_dialogs_tests;
mod ru_spoilers_tests;
mod transcript_composer_tests;
mod views_tests;

/// RAII guard that switches `pled_harness_i18n` language for a test and restores it on drop.
pub(super) struct LocaleGuard {
    prev: String,
}

impl LocaleGuard {
    pub(super) fn set(lang: &str) -> Self {
        let prev = pled_harness_i18n::current_language();
        pled_harness_i18n::set_language(lang);
        Self { prev }
    }
}

impl Drop for LocaleGuard {
    fn drop(&mut self) {
        pled_harness_i18n::set_language(&self.prev);
    }
}

pub(super) fn out_dir() -> PathBuf {
    let dir = std::env::var_os("PLED_VISUAL_AUDIT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("pled-visual-audit"));
    std::fs::create_dir_all(&dir).expect("create visual audit output dir");
    dir
}

pub(super) fn out_subdir(sub: &str) -> PathBuf {
    let dir = out_dir().join(sub);
    std::fs::create_dir_all(&dir).expect("create visual audit subdir");
    dir
}

pub(super) fn new_headless(mode: ThemeMode) -> HeadlessAppContext {
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });
    cx.update(|cx| {
        crate::fonts::register(cx);
        Theme::init(mode, cx);
    });
    cx
}

pub(super) fn draw_and_save(
    cx: &mut HeadlessAppContext,
    window: gpui::AnyWindowHandle,
    name: &str,
) -> PathBuf {
    draw_and_save_in(cx, window, "", name)
}

pub(super) fn draw_and_save_in(
    cx: &mut HeadlessAppContext,
    window: gpui::AnyWindowHandle,
    subdir: &str,
    name: &str,
) -> PathBuf {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    })
    .expect("draw window");
    cx.run_until_parked();
    let img = cx.capture_screenshot(window).expect("capture screenshot");
    let dir = if subdir.is_empty() {
        out_dir()
    } else {
        out_subdir(subdir)
    };
    let path = dir.join(format!("{name}.png"));
    img.save(&path).expect("save png");
    println!(
        "SAVED {} ({}x{})",
        path.display(),
        img.width(),
        img.height()
    );
    path
}

pub(super) fn step_and_draw(
    cx: &mut HeadlessAppContext,
    window: gpui::AnyWindowHandle,
    total_ms: u64,
) {
    let mut elapsed = 0u64;
    while elapsed < total_ms {
        let step = (total_ms - elapsed).min(16);
        cx.advance_clock(Duration::from_millis(step));
        cx.update_window(window, |_, window, cx| {
            let _ = window.simulate_next_frame(cx);
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("step frame");
        cx.run_until_parked();
        elapsed += step;
    }
}

pub(super) fn move_mouse(
    cx: &mut HeadlessAppContext,
    window: gpui::AnyWindowHandle,
    pos: (f32, f32),
) {
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(pos.0), px(pos.1)),
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
        let _ = window.draw(cx);
    })
    .expect("dispatch mouse move");
    cx.run_until_parked();
}

pub(super) fn sample_png_bytes(r: u8, g: u8, b: u8) -> Arc<[u8]> {
    let mut img = RgbImage::new(160, 100);
    for (x, y, px_rgb) in img.enumerate_pixels_mut() {
        let stripe = if (x / 16 + y / 16) % 2 == 0 { 0 } else { 24 };
        *px_rgb = Rgb([
            r.saturating_add(stripe),
            g.saturating_add(stripe),
            b.saturating_add(stripe),
        ]);
    }
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImgFormat::Png)
        .expect("encode sample png");
    Arc::from(out)
}

pub(super) fn sample_composer_image(name: &str, r: u8, g: u8, b: u8) -> ComposerImage {
    let bytes = sample_png_bytes(r, g, b);
    let _ = ImageFormat::Png;
    ComposerImage {
        bytes,
        mime: "image/png".to_owned(),
        name: Some(name.to_owned()),
        path: None,
        uploaded: None,
    }
}

pub(super) fn sample_meta(
    id: &str,
    name: &str,
    branch: &str,
    dirty: bool,
    age_secs: u64,
) -> SessionMeta {
    let now = now_ms();
    let mut meta = SessionMeta::new(
        SessionId::new(id),
        PathBuf::from("/home/hadvart/Documents/zed/codeapp"),
        ModelRoute::new("anthropic", "claude-sonnet-4-6"),
    );
    meta.name = Some(name.to_owned());
    meta.git_branch = Some(branch.to_owned());
    meta.git_dirty = Some(dirty);
    meta.effort = Effort::High;
    meta.mode = Mode::Auto;
    meta.created_at_ms = now.saturating_sub(age_secs * 1000 + 60_000);
    meta.updated_at_ms = now.saturating_sub(age_secs * 1000);
    meta.first_prompt = Some(name.to_owned());
    meta
}

pub(super) fn sample_app_model(tmp: &tempfile::TempDir) -> (AppModel, tokio::runtime::Runtime) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    let paths = Paths::under(tmp.path());
    let mut model = AppModel::new(
        Config::default(),
        paths,
        PathBuf::from("/home/hadvart/Documents/zed/codeapp"),
        rt.handle().clone(),
    );
    let now = Instant::now();
    model.core.push_toast(
        ToastLevel::Info,
        "Сессия сохранена локально".to_owned(),
        None,
        now,
    );
    model.core.push_toast(
        ToastLevel::Error,
        "Upload failed for screenshot_04.png".to_owned(),
        Some("daemon rejected chunk at offset 1572864 (sha256 mismatch)".to_owned()),
        now,
    );
    model.core.push_toast(
        ToastLevel::Warn,
        "prompt not sent".to_owned(),
        Some("press Enter to retry".to_owned()),
        now,
    );
    (model, rt)
}

pub(super) fn sample_usage() -> UsageTotals {
    UsageTotals {
        input: 48_200,
        output: 6_340,
        cache_read: 18_500,
        cache_write: 2_100,
        turns: 7,
        cost_usd: Some(0.42),
        unpriced_requests: 0,
        ..UsageTotals::default()
    }
}

pub(super) fn rich_markdown_sample() -> &'static str {
    "# Проверка вёрстки и переносов\n\n\
Короткое описание с `inline_code_identifier_that_should_wrap_gracefully` и русским текстом.\n\n\
- Первый пункт списка: проверка шрифта IBM Plex Sans и кириллицы\n\
- Второй пункт списка: длинный путь `crates/pled-harness-gui/src/transcript/tools/tool_row_render_output_and_wrapping.rs`\n\n\
> Цитата: убеждаемся, что ни одна строка не вылезает за правую границу карточки.\n\n\
| Модуль | Статус | Задержка | Примечание | Ветка |\n\
| --- | --- | --- | --- | --- |\n\
| `pled-harness-client` | OK | 12ms | NDJSON 8 MiB guard | `dev` |\n\
| `pled-harness-daemon` | OK | 44ms | Chunked upload roundtrip (8 PNG > 10 MiB) | `dev` |\n\
| `pled-harness-gui` | OK | 16ms | Spoiler hover spring + wrap_lines(true) | `dev` |\n\n\
```rust\n\
pub fn very_long_unbreakable_signature_check(alpha_component: &str, beta_component: &str, gamma_component: &str) -> Result<String, &'static str> {\n\
    Ok(format!(\"{alpha_component}::{beta_component}::{gamma_component}::super_long_identifier_without_any_spaces_1234567890_abcdefghijklmnopqrstuvwxyz\"))\n\
}\n\
```\n"
}

pub(super) fn bash_repro_row() -> ToolCallRow {
    ToolCallRow::new("call_bash_0", "Bash", ToolRowStatus::Failed)
        .kind(ToolKind::Bash)
        .title("Bash")
        .command("sleep 0")
        .exit_code(1)
        .duration_ms(1)
        .output(
            "Waiting refused: background work is still running. Do NOT sleep or poll for it.\n\
             long_unbroken_token_without_spaces_0123456789abcdefghijklmnopqrstuvwxyz_0123456789abcdefghijklmnopqrstuvwxyz_0123456789abcdefghijklmnopqrstuvwxyz_END_MARKER",
        )
}

pub(super) fn sample_group_row() -> ToolGroup {
    ToolGroup::from_items(vec![
        ToolCallRow::new("g1", "Read", ToolRowStatus::Ok)
            .kind(ToolKind::Read)
            .title("crates/pled-harness-gui/src/widgets/spoiler.rs"),
        ToolCallRow::new("g2", "Grep", ToolRowStatus::Ok)
            .kind(ToolKind::Search)
            .title("spoiler_cloud"),
        ToolCallRow::new("g3", "Read", ToolRowStatus::Ok)
            .kind(ToolKind::Read)
            .title("crates/pled-harness-gui/src/shell/sidebar_rows.rs"),
    ])
}

pub(super) fn sample_diff_patch() -> &'static str {
    "--- a/crates/pled-harness-gui/src/widgets/spoiler.rs\n\
+++ b/crates/pled-harness-gui/src/widgets/spoiler.rs\n\
@@ -230,6 +230,9 @@ pub fn spoiler_cloud(\n\
     height: Pixels,\n\
     color: Hsla,\n\
     animate: bool,\n\
 ) -> AnyElement {\n\
-    div().w_full().h(height).child(canvas_old_implementation_with_very_long_line_that_must_not_overflow_border())\n\
+    spoiler_cloud_masked(seed, desired_width_px, height, color, animate, 1.0, 0.0)\n\
+    // Hover reveals real title smoothly in flow without shifting surrounding chips or clipping descenders\n\
 }\n"
}
