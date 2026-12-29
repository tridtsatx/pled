//! `pled plugins`: manage plugins (plain English output for `pled-daemon`).

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use anyhow::Context;
use pled_harness_plugin::sink::NoopUiSink;
use pled_harness_plugin::types::PluginKind;
use pled_harness_plugin::{PluginHost, ValidationSeverity, validate_plugin_dir};
use pled_harness_types::Config;

use crate::cli::PluginsAction;

pub fn run(action: Option<PluginsAction>, config: &Config) -> anyhow::Result<()> {
    match action.unwrap_or(PluginsAction::List) {
        PluginsAction::List => run_list(config),
        PluginsAction::Check { dir } => run_check(dir.as_deref()),
    }
}

pub fn run_check(dir: Option<&Path>) -> anyhow::Result<()> {
    let target = dir.unwrap_or_else(|| Path::new("."));
    let report = validate_plugin_dir(target);
    let valid = write_check_report(&report, target, &mut std::io::stdout())?;
    if !valid {
        let count = report.errors().count();
        anyhow::bail!(
            "plugin check failed with {count} error{}",
            if count == 1 { "" } else { "s" }
        );
    }
    Ok(())
}

fn write_check_report(
    report: &pled_harness_plugin::PluginValidationReport,
    target: &Path,
    out: &mut impl Write,
) -> anyhow::Result<bool> {
    if let Some(manifest) = &report.manifest {
        writeln!(
            out,
            "Plugin {} v{} ({}) — {}",
            manifest.name,
            manifest.version,
            manifest.kind,
            target.display()
        )?;
    } else {
        writeln!(out, "Plugin — {}", target.display())?;
    }
    for issue in &report.issues {
        let level = match issue.severity {
            ValidationSeverity::Error => "error",
            ValidationSeverity::Warning => "warning",
        };
        match issue.path.as_deref() {
            Some(path) => writeln!(
                out,
                "  [{level}] {} ({path}): {}",
                issue.code, issue.message
            )?,
            None => writeln!(out, "  [{level}] {}: {}", issue.code, issue.message)?,
        }
    }
    if report.issues.is_empty() {
        writeln!(out, "  ok (no errors or warnings)")?;
    } else if report.is_valid() {
        let warnings = report.warnings().count();
        writeln!(
            out,
            "  ok ({warnings} warning{})",
            if warnings == 1 { "" } else { "s" }
        )?;
    }
    Ok(report.is_valid())
}

pub fn run_list(config: &Config) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("failed to create tokio runtime")?;

    let has_errors = rt.block_on(async { list_plugins(config, &mut std::io::stdout()).await })?;
    if has_errors {
        anyhow::bail!("one or more plugins failed to load");
    }
    Ok(())
}

pub async fn list_plugins(config: &Config, out: &mut impl Write) -> anyhow::Result<bool> {
    let host = PluginHost::load(&config.plugins, Arc::new(NoopUiSink)).await;
    let list = host.list();

    writeln!(
        out,
        "{:<16}  {:<9}  {:<6}  {:<20}  {:<20}  ERROR",
        "NAME", "VERSION", "KIND", "TOOLS", "COMMANDS"
    )?;

    let mut has_errors = !host.errors.is_empty();

    for p in &list {
        if p.error.is_some() {
            has_errors = true;
        }
        let ver = if p.version.is_empty() {
            "-"
        } else {
            &p.version
        };
        let kind = match p.kind {
            Some(PluginKind::Lua) => "lua",
            Some(PluginKind::Wasm) => "wasm",
            None => "-",
        };
        let tools = if p.tools.is_empty() {
            "-".to_string()
        } else {
            p.tools
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let cmds = if p.commands.is_empty() {
            "-".to_string()
        } else {
            p.commands
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let err = p.error.as_deref().unwrap_or("-");

        writeln!(
            out,
            "{:<16}  {:<9}  {:<6}  {:<20}  {:<20}  {}",
            p.name, ver, kind, tools, cmds, err
        )?;
    }

    Ok(has_errors)
}
