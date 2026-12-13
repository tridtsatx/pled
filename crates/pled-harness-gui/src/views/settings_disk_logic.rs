//! Settings › Disk: how the daemon's [`DiskUsage`] reads on the page. Pure functions of the
//! report and the clock, tested without a window.

use pled_harness_i18n::{t, tr};
use pled_harness_types::{
    DISK_CACHE, DISK_CATEGORY_IDS, DISK_LOGS, DiskCategory, DiskUsage, human_bytes,
};

use super::context_math::allocate_widths;
use super::settings_remote_logic::ago;

/// Narrowest a category's slice of the bar is drawn, so a tiny one stays visible.
pub const BAR_MIN_SEGMENT_PX: f32 = 3.0;

/// How the category list is ordered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiskSort {
    #[default]
    Size,
    Files,
    Name,
}

impl DiskSort {
    pub const ALL: [Self; 3] = [Self::Size, Self::Files, Self::Name];

    pub fn label(self) -> String {
        match self {
            Self::Size => t!("settings-disk-sort-size"),
            Self::Files => t!("settings-disk-sort-files"),
            Self::Name => t!("settings-disk-sort-name"),
        }
    }
}

/// The two clean-ups the page offers, each behind a confirm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskAction {
    ClearCache,
    DeleteOldLogs,
}

impl DiskAction {
    /// The category whose `reclaimable` bytes this action gives back.
    pub fn category(self) -> &'static str {
        match self {
            Self::ClearCache => DISK_CACHE,
            Self::DeleteOldLogs => DISK_LOGS,
        }
    }

    /// The button at rest, with what pressing it would free.
    pub fn label(self, reclaimable: u64) -> String {
        if reclaimable == 0 {
            match self {
                Self::ClearCache => t!("settings-disk-button-clear-cache"),
                Self::DeleteOldLogs => t!("settings-disk-button-delete-logs"),
            }
        } else {
            let size = human_bytes(reclaimable);
            match self {
                Self::ClearCache => t!("settings-disk-button-clear-cache-size", size = size),
                Self::DeleteOldLogs => t!("settings-disk-button-delete-logs-size", size = size),
            }
        }
    }

    /// The button once pressed: the second press is the confirm.
    pub fn confirm_label(self) -> String {
        match self {
            Self::ClearCache => t!("settings-disk-confirm-clear-cache"),
            Self::DeleteOldLogs => t!("settings-disk-confirm-delete-logs"),
        }
    }

    /// What the confirm will do, shown while armed.
    pub fn warning(self) -> String {
        match self {
            Self::ClearCache => t!("settings-disk-warning-clear-cache"),
            Self::DeleteOldLogs => t!("settings-disk-warning-delete-logs"),
        }
    }
}

/// What a press of `action` can give back; the button is idle at zero.
pub fn reclaimable(usage: &DiskUsage, action: DiskAction) -> u64 {
    usage.reclaimable(action.category())
}

/// Categories with something in them (or cut short), in `sort` order. Size and files put
/// the biggest first and break ties by the wire order, so a refresh does not shuffle equals.
pub fn sorted(usage: &DiskUsage, sort: DiskSort) -> Vec<&DiskCategory> {
    let mut shown: Vec<&DiskCategory> = usage
        .categories
        .iter()
        .filter(|c| c.bytes > 0 || c.files > 0 || c.partial)
        .collect();
    let order = |c: &DiskCategory| color_index(&c.id);
    match sort {
        DiskSort::Size => shown.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(order(a).cmp(&order(b)))),
        DiskSort::Files => {
            shown.sort_by(|a, b| b.files.cmp(&a.files).then(order(a).cmp(&order(b))))
        }
        DiskSort::Name => shown.sort_by(|a, b| {
            category_label(a)
                .to_lowercase()
                .cmp(&category_label(b).to_lowercase())
                .then(order(a).cmp(&order(b)))
        }),
    }
    shown
}

/// A category's name in the language in use. The daemon sends an English `label`; the id
/// picks the translation, and an id this build does not know keeps the daemon's label.
pub fn category_label(category: &DiskCategory) -> String {
    let key = match category.id.as_str() {
        "program" => pled_harness_i18n::key!("settings-disk-category-program"),
        "sessions" => pled_harness_i18n::key!("settings-disk-category-sessions"),
        "images" => pled_harness_i18n::key!("settings-disk-category-images"),
        "memory" => pled_harness_i18n::key!("settings-disk-category-memory"),
        "plugins" => pled_harness_i18n::key!("settings-disk-category-plugins"),
        "skills" => pled_harness_i18n::key!("settings-disk-category-skills"),
        "cache" => pled_harness_i18n::key!("settings-disk-category-cache"),
        "logs" => pled_harness_i18n::key!("settings-disk-category-logs"),
        "task_output" => pled_harness_i18n::key!("settings-disk-category-task-output"),
        "providers" => pled_harness_i18n::key!("settings-disk-category-providers"),
        "state" => pled_harness_i18n::key!("settings-disk-category-state"),
        "config" => pled_harness_i18n::key!("settings-disk-category-config"),
        "other" => pled_harness_i18n::key!("settings-disk-category-other"),
        _ => return category.label.clone(),
    };
    tr(key)
}

/// A category's place in the palette: its wire position, so its colour never moves when
/// the sort or the sizes do. An id this build does not know takes the last colour.
pub fn color_index(id: &str) -> usize {
    DISK_CATEGORY_IDS
        .iter()
        .position(|known| *known == id)
        .unwrap_or(DISK_CATEGORY_IDS.len() - 1)
}

/// `/home/me/.cache/pled` → `~/.cache/pled` when `home` is the user's home.
pub fn shorten_path(path: &str, home: Option<&str>) -> String {
    let Some(home) = home
        .map(|h| h.trim_end_matches('/'))
        .filter(|h| !h.is_empty())
    else {
        return path.to_owned();
    };
    match path.strip_prefix(home) {
        Some("") => "~".to_owned(),
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_owned(),
    }
}

/// `1.2 MiB`, or `≥ 1.2 MiB` for a part the walk did not finish.
pub fn size_text(bytes: u64, partial: bool) -> String {
    if partial {
        format!("≥ {}", human_bytes(bytes))
    } else {
        human_bytes(bytes)
    }
}

/// `1 file`, `1,204 files`, with `≥` when cut short.
pub fn files_text(files: u64, partial: bool) -> String {
    let digits = files.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let text = t!(
        "settings-disk-files-count",
        count = files,
        grouped = &grouped
    );
    if partial { format!("≥ {text}") } else { text }
}

/// The headline: what Pled Harness takes in all.
pub fn total_line(usage: &DiskUsage) -> String {
    t!(
        "settings-disk-total-line",
        size = size_text(usage.total_bytes(), usage.partial),
        files = files_text(usage.total_files(), usage.partial)
    )
}

/// What the disk has left, when the daemon could tell.
pub fn free_line(usage: &DiskUsage) -> Option<String> {
    let free = usage.free_bytes?;
    Some(match usage.disk_bytes {
        Some(total) if total > 0 => t!(
            "settings-disk-free-of-total",
            free = human_bytes(free),
            total = human_bytes(total),
            percent = total.saturating_sub(free).saturating_mul(100) / total
        ),
        _ => t!("settings-disk-free-only", free = human_bytes(free)),
    })
}

/// Why some numbers carry `≥`.
pub fn partial_hint(usage: &DiskUsage) -> Option<String> {
    usage.partial.then(|| t!("settings-disk-partial-hint"))
}

/// When the walk ended.
pub fn scanned_line(usage: &DiskUsage, now_ms: u64) -> String {
    let at = (usage.scanned_at_ms / 1000) as i64;
    t!(
        "settings-disk-scanned-line",
        when = ago(at, (now_ms / 1000) as i64)
    )
}

/// Each shown category's share of `width_px`, as a fraction of it, in the order given.
/// Categories without bytes get none (a part that is only a few files still shows).
pub fn bar_fractions(shown: &[&DiskCategory], width_px: f32) -> Vec<f32> {
    let weights: Vec<u64> = shown.iter().map(|c| c.bytes.max(1)).collect();
    allocate_widths(&weights, width_px, 0.0, BAR_MIN_SEGMENT_PX)
        .into_iter()
        .map(|w| w / width_px)
        .collect()
}

#[cfg(test)]
#[path = "settings_disk_logic_tests.rs"]
mod settings_disk_logic_tests;
