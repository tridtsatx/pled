//! Static validation for plugin directories (`plugin.toml`, permissions,
//! size/count limits, and side-effect-free Lua sandbox compilation).

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::marketplace::manifest::is_valid_plugin_name;
use crate::types::{PluginKind, PluginManifest, PluginPermissions};
use crate::validate_lua::validate_lua_files;

/// Maximum total size of files inside a plugin directory (16 MiB).
pub const MAX_PLUGIN_DIR_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum number of files inside a plugin directory.
pub const MAX_PLUGIN_FILE_COUNT: usize = 256;
/// Maximum size of `plugin.toml` (64 KiB).
pub const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
/// Maximum size of a single Lua script (1 MiB).
pub const MAX_LUA_SCRIPT_BYTES: u64 = 1024 * 1024;
/// Maximum number of `.lua` files scanned inside a plugin directory.
pub const MAX_LUA_FILES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValidationSeverity {
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub severity: ValidationSeverity,
    pub code: String,
    pub message: String,
    pub path: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginValidationReport {
    pub valid: bool,
    pub manifest: Option<PluginManifest>,
    pub issues: Vec<ValidationIssue>,
}

impl PluginValidationReport {
    pub fn errors(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues
            .iter()
            .filter(|issue| issue.severity == ValidationSeverity::Error)
    }

    pub fn warnings(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues
            .iter()
            .filter(|issue| issue.severity == ValidationSeverity::Warning)
    }

    pub fn is_valid(&self) -> bool {
        self.valid
    }

    pub(crate) fn error(&mut self, code: &str, message: impl Into<String>, path: Option<String>) {
        self.issues.push(ValidationIssue {
            severity: ValidationSeverity::Error,
            code: code.to_string(),
            message: message.into(),
            path,
        });
    }

    pub(crate) fn warn(&mut self, code: &str, message: impl Into<String>, path: Option<String>) {
        self.issues.push(ValidationIssue {
            severity: ValidationSeverity::Warning,
            code: code.to_string(),
            message: message.into(),
            path,
        });
    }

    fn finalize(mut self) -> Self {
        self.valid = !self
            .issues
            .iter()
            .any(|issue| issue.severity == ValidationSeverity::Error);
        self
    }
}

/// Validates a plugin directory without executing any plugin code.
pub fn validate_plugin_dir(dir: &Path) -> PluginValidationReport {
    let mut report = PluginValidationReport::default();

    if !dir.exists() {
        report.error(
            "missing_dir",
            format!("plugin directory does not exist: {}", dir.display()),
            None,
        );
        return report.finalize();
    }
    if !dir.is_dir() {
        report.error(
            "not_a_dir",
            format!("plugin path is not a directory: {}", dir.display()),
            None,
        );
        return report.finalize();
    }

    let canon_dir = match std::fs::canonicalize(dir) {
        Ok(p) => p,
        Err(e) => {
            report.error(
                "unreadable_dir",
                format!("failed to canonicalize plugin directory: {e}"),
                None,
            );
            return report.finalize();
        }
    };

    let lua_files = scan_dir_limits(&canon_dir, &mut report);

    let manifest_path = canon_dir.join("plugin.toml");
    let manifest = match read_and_parse_manifest(&manifest_path, &mut report) {
        Some(m) => m,
        None => return report.finalize(),
    };

    validate_manifest_fields(&manifest, &canon_dir, &mut report);
    validate_permissions(&manifest.permissions, &mut report);

    match manifest.kind {
        PluginKind::Lua => {
            validate_lua_files(&canon_dir, &lua_files, &manifest.permissions, &mut report)
        }
        PluginKind::Wasm => {
            let entry_path = canon_dir.join(manifest.entry_path());
            if let Ok(meta) = std::fs::metadata(&entry_path)
                && meta.len() == 0
            {
                report.error(
                    "empty_wasm",
                    "wasm entry file is empty",
                    Some(manifest.entry_path().to_string_lossy().into_owned()),
                );
            }
        }
    }

    report.manifest = Some(manifest);
    report.finalize()
}

fn scan_dir_limits(root: &Path, report: &mut PluginValidationReport) -> Vec<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;
    let mut lua_files = Vec::new();

    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) => {
                report.error(
                    "unreadable_dir",
                    format!("failed to read directory {}: {e}", dir.display()),
                    rel_display(root, &dir),
                );
                continue;
            }
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if ft.is_symlink() {
                if let Ok(target) = std::fs::canonicalize(&path) {
                    if !target.starts_with(root) {
                        report.error(
                            "symlink_escape",
                            "symlink escapes plugin directory",
                            rel_display(root, &path),
                        );
                    }
                } else {
                    report.warn(
                        "dangling_symlink",
                        "symlink target could not be resolved",
                        rel_display(root, &path),
                    );
                }
                continue;
            }
            if ft.is_dir() {
                stack.push(path);
                continue;
            }
            file_count += 1;
            if file_count > MAX_PLUGIN_FILE_COUNT {
                report.error(
                    "too_many_files",
                    format!("plugin exceeds maximum of {MAX_PLUGIN_FILE_COUNT} files"),
                    None,
                );
                return lua_files;
            }
            if let Ok(meta) = entry.metadata() {
                total_bytes = total_bytes.saturating_add(meta.len());
                if total_bytes > MAX_PLUGIN_DIR_BYTES {
                    report.error(
                        "dir_too_large",
                        format!("plugin exceeds maximum size of {MAX_PLUGIN_DIR_BYTES} bytes"),
                        rel_display(root, &path),
                    );
                    return lua_files;
                }
            }
            if path.extension().and_then(|s| s.to_str()) == Some("lua") {
                lua_files.push(path);
            }
        }
    }

    lua_files.sort();
    lua_files
}

fn read_and_parse_manifest(
    path: &Path,
    report: &mut PluginValidationReport,
) -> Option<PluginManifest> {
    if !path.is_file() {
        report.error(
            "missing_manifest",
            "missing plugin.toml",
            Some("plugin.toml".to_string()),
        );
        return None;
    }
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            report.error(
                "unreadable_manifest",
                format!("failed to stat plugin.toml: {e}"),
                Some("plugin.toml".to_string()),
            );
            return None;
        }
    };
    if meta.len() > MAX_MANIFEST_BYTES {
        report.error(
            "manifest_too_large",
            format!("plugin.toml exceeds {MAX_MANIFEST_BYTES} bytes"),
            Some("plugin.toml".to_string()),
        );
        return None;
    }
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            report.error(
                "unreadable_manifest",
                format!("failed to read plugin.toml: {e}"),
                Some("plugin.toml".to_string()),
            );
            return None;
        }
    };
    match toml::from_str::<PluginManifest>(&raw) {
        Ok(m) => Some(m),
        Err(e) => {
            report.error(
                "invalid_manifest",
                format!("invalid plugin.toml: {e}"),
                Some("plugin.toml".to_string()),
            );
            None
        }
    }
}

fn validate_manifest_fields(
    manifest: &PluginManifest,
    canon_dir: &Path,
    report: &mut PluginValidationReport,
) {
    if !is_valid_plugin_name(&manifest.name) {
        report.error(
            "invalid_name",
            format!("invalid plugin name '{}'", manifest.name),
            Some("plugin.toml".to_string()),
        );
    }
    if manifest.version.trim().is_empty() {
        report.error(
            "empty_version",
            "plugin version must not be empty",
            Some("plugin.toml".to_string()),
        );
    }

    let rel_entry = manifest.entry_path();
    if rel_entry.is_absolute()
        || rel_entry
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        report.error(
            "entry_escapes_dir",
            format!(
                "entry path '{}' must stay inside plugin directory",
                rel_entry.display()
            ),
            Some("plugin.toml".to_string()),
        );
        return;
    }

    let entry_path = canon_dir.join(&rel_entry);
    match std::fs::canonicalize(&entry_path) {
        Ok(canon_entry) => {
            if !canon_entry.starts_with(canon_dir) {
                report.error(
                    "entry_escapes_dir",
                    "entry path resolves outside plugin directory",
                    Some(rel_entry.to_string_lossy().into_owned()),
                );
            } else if !canon_entry.is_file() {
                report.error(
                    "missing_entry",
                    format!("entry path is not a file: {}", rel_entry.display()),
                    Some(rel_entry.to_string_lossy().into_owned()),
                );
            }
        }
        Err(_) => {
            report.error(
                "missing_entry",
                format!("entry file not found: {}", rel_entry.display()),
                Some(rel_entry.to_string_lossy().into_owned()),
            );
        }
    }
}

fn validate_permissions(perms: &PluginPermissions, report: &mut PluginValidationReport) {
    if perms.exec && perms.allowed_commands.is_empty() {
        report.warn(
            "unrestricted_exec",
            "permissions.exec is enabled without allowed_commands",
            Some("plugin.toml".to_string()),
        );
    }
    for cmd in &perms.allowed_commands {
        if cmd.trim().is_empty() || cmd.chars().any(char::is_whitespace) || cmd.contains('\0') {
            report.error(
                "invalid_allowed_command",
                format!("invalid allowed_commands entry '{cmd}'"),
                Some("plugin.toml".to_string()),
            );
        }
    }
    for path in &perms.allowed_paths {
        let p = Path::new(path);
        if p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir)) {
            report.warn(
                "broad_allowed_path",
                format!("allowed_paths entry '{path}' extends outside cwd"),
                Some("plugin.toml".to_string()),
            );
        }
    }
    if perms.network {
        report.warn(
            "unused_permission_network",
            "permissions.network is declared but no Lua network API is exposed",
            Some("plugin.toml".to_string()),
        );
    }
    if perms.env {
        report.warn(
            "unused_permission_env",
            "permissions.env is declared but no raw environment API is exposed",
            Some("plugin.toml".to_string()),
        );
    }
}

pub(crate) fn rel_display(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root)
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
#[path = "validate_tests.rs"]
mod validate_tests;
