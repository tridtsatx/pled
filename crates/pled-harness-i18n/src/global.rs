//! The process-wide language: one [`Localizer`] behind an [`ArcSwap`], swapped when the
//! language changes. Lookups are a lock-free load plus the formatting itself, so they are
//! safe in render paths; the daemon never translates and never loads this.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use arc_swap::ArcSwap;

use crate::arg::Arg;
use crate::catalog;
use crate::locale::{self, FALLBACK};
use crate::localizer::{LoadReport, Localizer, UserFiles};

static CURRENT: LazyLock<ArcSwap<Localizer>> =
    LazyLock::new(|| ArcSwap::from_pointee(Localizer::builtin()));
static GENERATION: AtomicU64 = AtomicU64::new(0);
static SETTINGS: Mutex<Settings> = Mutex::new(Settings::new());

struct Settings {
    /// Where the user's `<lang>.ftl` files live.
    dir: Option<PathBuf>,
    /// The `ui.language` value the current localizer was built for; `None` until one is set
    /// (and again after [`init`] moves the directory).
    preference: Option<String>,
}

impl Settings {
    const fn new() -> Self {
        Self {
            dir: None,
            preference: None,
        }
    }
}

fn settings() -> MutexGuard<'static, Settings> {
    // A poisoned lock only means another thread panicked mid-switch; the data is plain.
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Counts every language change and reload. A cache of translated text compares it with the
/// value it was built under and rebuilds when it moved.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// The language code in use (`en`, `ru`, a user file's code).
pub fn current_language() -> String {
    CURRENT.load().code().to_owned()
}

/// Looks `key` up with `args`. A key neither the language nor English has comes back as the
/// key itself, so a hole is visible on screen and never a panic.
pub fn tr_args(key: &str, args: &[(&str, Arg)]) -> String {
    CURRENT
        .load()
        .get(key, args)
        .unwrap_or_else(|| key.to_owned())
}

/// [`tr_args`] without arguments.
pub fn tr(key: &str) -> String {
    tr_args(key, &[])
}

/// The message `key`, or `fallback` when no language has it. For text whose English source
/// lives elsewhere (the config registry's labels): the `.ftl` entry is optional there.
pub fn tr_or(key: &str, fallback: &str) -> String {
    CURRENT
        .load()
        .get(key, &[])
        .unwrap_or_else(|| fallback.to_owned())
}

/// Tells the crate where the user's locale files live. Nothing is read until a language is
/// set. Call before [`set_language`]; the same directory again changes nothing.
pub fn init(locales_dir: &Path) {
    let mut guard = settings();
    if guard.dir.as_deref() != Some(locales_dir) {
        guard.dir = Some(locales_dir.to_owned());
        guard.preference = None;
    }
}

/// Applies a `ui.language` value: `auto`, a code, or a user file's code. Returns whether the
/// language was rebuilt, which is also when [`generation`] moves; the same preference again
/// does nothing.
pub fn set_language(preference: &str) -> bool {
    let preference = preference.trim();
    let mut guard = settings();
    if guard.preference.as_deref() == Some(preference) {
        return false;
    }
    rebuild(&mut guard, preference);
    true
}

/// Re-reads the user files for the current preference, after one was edited by hand.
pub fn reload() -> LoadReport {
    let mut guard = settings();
    let preference = guard.preference.clone().unwrap_or_default();
    rebuild(&mut guard, &preference)
}

fn rebuild(guard: &mut Settings, preference: &str) -> LoadReport {
    let available: Vec<String> = available_in(guard.dir.as_deref())
        .into_iter()
        .map(|l| l.code)
        .collect();
    let code = locale::negotiate(&locale::requested(preference), &available);
    let user = read_user_files(guard.dir.as_deref(), &[&code, FALLBACK]);
    let (localizer, report) = Localizer::load(&code, &user);
    CURRENT.store(Arc::new(localizer));
    guard.preference = Some(preference.to_owned());
    GENERATION.fetch_add(1, Ordering::Relaxed);
    report
}

/// One language the user can pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    pub code: String,
    /// The language's own name (`Русский`), its `lang-name` message, else the code.
    pub name: String,
    pub embedded: bool,
    /// A `<code>.ftl` exists in the user's locale directory (adds or overrides).
    pub user_file: bool,
}

/// Embedded languages plus every `<code>.ftl` in the user's locale directory, English first
/// then by code. Reads the directory: call it when a picker opens, not per frame.
pub fn available_languages() -> Vec<Language> {
    available_in(settings().dir.as_deref())
}

fn available_in(dir: Option<&Path>) -> Vec<Language> {
    let mut out: Vec<Language> = catalog::embedded_codes()
        .into_iter()
        .map(|code| Language {
            code: code.to_owned(),
            name: embedded_name(code),
            embedded: true,
            user_file: false,
        })
        .collect();
    if let Some(dir) = dir
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "ftl") {
                continue;
            }
            let Some(code) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(locale::normalize)
            else {
                continue;
            };
            let name = std::fs::read_to_string(&path)
                .ok()
                .and_then(|s| catalog::language_name(&s));
            match out.iter_mut().find(|l| l.code.eq_ignore_ascii_case(&code)) {
                Some(existing) => existing.user_file = true,
                None => out.push(Language {
                    name: name.unwrap_or_else(|| code.clone()),
                    code,
                    embedded: false,
                    user_file: true,
                }),
            }
        }
    }
    out.sort_by(|a, b| {
        (a.code != FALLBACK, a.code.to_lowercase())
            .cmp(&(b.code != FALLBACK, b.code.to_lowercase()))
    });
    out
}

fn embedded_name(code: &str) -> String {
    catalog::embedded_sources(code)
        .iter()
        .find_map(|(_, source)| catalog::language_name(source))
        .unwrap_or_else(|| code.to_owned())
}

/// The `<code>.ftl` text of each wanted code, when the user has one.
fn read_user_files(dir: Option<&Path>, codes: &[&str]) -> UserFiles {
    let mut files = UserFiles::default();
    let Some(dir) = dir else { return files };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "ftl") {
            continue;
        }
        let Some(code) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(locale::normalize)
        else {
            continue;
        };
        if codes.iter().any(|c| c.eq_ignore_ascii_case(&code))
            && let Ok(text) = std::fs::read_to_string(&path)
        {
            files.0.insert(code, text);
        }
    }
    files
}
