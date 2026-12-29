//! `pled update [--check] [--variant v3|v4|musl]`: look for a newer release and, without
//! `--check`, install it over this binary (the same verified, atomic replacement the
//! daemon's automatic update does).

use std::io::Write;

use anyhow::{Context, bail};
use pled_harness_app::state::install_hint;
use pled_harness_i18n::t;
use pled_harness_types::{Config, UpdateChannel, version_newer};
use pled_harness_update::{UpdateError, fetch_listing_for, newest_for_channel};

use crate::cli::{UpdateChannelArg, UpdateVariant};

#[cfg(test)]
#[path = "update_cmd_tests.rs"]
mod update_cmd_tests;

pub fn run(
    check: bool,
    variant: Option<UpdateVariant>,
    channel: Option<UpdateChannelArg>,
    paths: &pled_harness_config::Paths,
    config: &Config,
) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("failed to create tokio runtime")?;
    rt.block_on(update(
        check,
        variant,
        channel.map(UpdateChannelArg::into_channel),
        paths,
        config,
        &mut std::io::stdout(),
    ))
}

/// The variant to look at: the one asked for, else this build's own.
fn variant_of(asked: Option<UpdateVariant>) -> &'static str {
    asked.map_or(
        pled_harness_update::own_variant(pled_harness_config::BUILD_VARIANT),
        UpdateVariant::name,
    )
}

async fn update(
    check: bool,
    asked: Option<UpdateVariant>,
    asked_channel: Option<UpdateChannel>,
    paths: &pled_harness_config::Paths,
    config: &Config,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let variant = variant_of(asked);
    let channel = asked_channel.unwrap_or(config.update.channel);
    let current = pled_harness_update::CURRENT_VERSION;
    let client = pled_harness_update::http_client(config.provider.proxy.as_deref())
        .map_err(anyhow::Error::msg)
        .with_context(|| t!("cli-update-http-client-failed"))?;
    let releases = fetch_listing_for(&client, &config.update.base_url, channel)
        .await
        .with_context(|| t!("cli-update-listing-failed"))?;
    writeln!(
        out,
        "{}",
        t!("cli-update-current", version = current, variant = variant)
    )?;
    let Some(release) = newest_for_channel(&releases, variant, channel) else {
        writeln!(out, "{}", t!("cli-update-no-release", variant = variant))?;
        if variant == "dev" {
            writeln!(out, "{}", t!("cli-update-dev-hint"))?;
        }
        return Ok(());
    };
    writeln!(
        out,
        "{}",
        t!("cli-update-latest", version = &release.version)
    )?;
    let channel_switch = pled_harness_update::CURRENT_CHANNEL != channel;
    let needs_install = if channel_switch {
        release.version != current
    } else {
        version_newer(&release.version, current)
    };
    if !needs_install {
        writeln!(out, "{}", t!("cli-update-up-to-date"))?;
        return Ok(());
    }
    let exe = match pled_harness_update::replaceable_exe() {
        Ok(_) if check => {
            writeln!(out, "{}", t!("cli-update-available"))?;
            return Ok(());
        }
        Ok(exe) => exe,
        Err(reason) => {
            writeln!(
                out,
                "{}",
                t!("cli-update-cannot-replace", reason = reason.to_string())
            )?;
            writeln!(out, "{}", install_hint(&reason.update_source()))?;
            if check {
                return Ok(());
            }
            bail!("{}", t!("cli-update-not-updated"));
        }
    };
    writeln!(
        out,
        "{}",
        t!("cli-update-downloading", name = &release.name)
    )?;
    if pled_harness_update::CURRENT_CHANNEL == UpdateChannel::Stable
        && channel == UpdateChannel::Nightly
    {
        maybe_backup_db_offline(&paths.db_file());
    }
    let done = pled_harness_update::install_for_channel(
        &client,
        &config.update.base_url,
        channel,
        release,
        &exe,
    )
    .await
    .map_err(|err: UpdateError| {
        anyhow::anyhow!(t!("cli-update-install-failed", error = err.to_string()))
    })?;
    write_pending_marker(&paths.state_dir, &done.version, channel);
    writeln!(
        out,
        "{}",
        t!(
            "cli-update-done",
            version = &done.version,
            path = done.path.display().to_string()
        )
    )?;
    writeln!(out, "{}", t!("cli-update-restart-hint"))?;
    Ok(())
}

fn maybe_backup_db_offline(db_path: &std::path::Path) {
    if !db_path.is_file() {
        return;
    }
    let backup = db_path.with_file_name("pled.db.pre-nightly");
    if backup.exists() {
        return;
    }
    let wal = db_path.with_file_name("pled.db-wal");
    if std::fs::metadata(&wal).is_ok_and(|m| m.len() > 0) {
        log::info!(
            "skipping offline pre-nightly backup: active WAL present at {}",
            wal.display()
        );
        return;
    }
    let tmp = db_path.with_file_name("pled.db.pre-nightly.tmp");
    if std::fs::copy(db_path, &tmp).is_ok() && std::fs::rename(&tmp, &backup).is_ok() {
        log::info!(
            "created offline pre-nightly database backup at {}",
            backup.display()
        );
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn write_pending_marker(state_dir: &std::path::Path, version: &str, channel: UpdateChannel) {
    let path = state_dir.join("update-pending.json");
    let body = serde_json::json!({
        "target_version": version,
        "channel": channel.as_str(),
    });
    let tmp = state_dir.join("update-pending.json.tmp");
    if std::fs::create_dir_all(state_dir).is_ok() && std::fs::write(&tmp, body.to_string()).is_ok()
    {
        let _ = std::fs::rename(&tmp, &path);
    }
}
