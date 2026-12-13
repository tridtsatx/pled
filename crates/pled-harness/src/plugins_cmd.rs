//! `pled plugins`: manage plugins.

use std::io::Write;
use std::sync::Arc;

use anyhow::Context;
use pled_harness_i18n::{key, t, tr};
use pled_harness_plugin::PluginHost;
use pled_harness_plugin::sink::NoopUiSink;
use pled_harness_plugin::types::PluginKind;
use pled_harness_types::Config;

use crate::cli::PluginsAction;

#[cfg(test)]
mod plugins_cmd_tests;

pub fn run(action: Option<PluginsAction>, config: &Config) -> anyhow::Result<()> {
    match action.unwrap_or(PluginsAction::List) {
        PluginsAction::List => run_list(config),
    }
}

pub fn run_list(config: &Config) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;

    let has_errors = rt.block_on(async { list_plugins(config, &mut std::io::stdout()).await })?;
    if has_errors {
        anyhow::bail!(t!("cli-plugins-load-failed"));
    }
    Ok(())
}

pub async fn list_plugins(config: &Config, out: &mut impl Write) -> anyhow::Result<bool> {
    list_plugins_translated(config, out, &tr).await
}

async fn list_plugins_translated(
    config: &Config,
    out: &mut impl Write,
    translate: &impl Fn(&str) -> String,
) -> anyhow::Result<bool> {
    let host = PluginHost::load(&config.plugins, Arc::new(NoopUiSink)).await;
    let list = host.list();

    writeln!(
        out,
        "{:<16}  {:<9}  {:<6}  {:<20}  {:<20}  {}",
        translate(key!("cli-plugins-col-name")),
        translate(key!("cli-plugins-col-version")),
        translate(key!("cli-plugins-col-kind")),
        translate(key!("cli-plugins-col-tools")),
        translate(key!("cli-plugins-col-commands")),
        translate(key!("cli-plugins-col-error"))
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
