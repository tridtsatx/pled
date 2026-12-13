//! `pled update [--check] [--variant v3|v4|musl]`: look for a newer release and, without
//! `--check`, install it over this binary (the same verified, atomic replacement the
//! daemon's automatic update does).

use std::io::Write;

use anyhow::{Context, bail};
use pled_harness_app::state::install_hint;
use pled_harness_i18n::t;
use pled_harness_types::{Config, version_newer};
use pled_harness_update::{UpdateError, fetch_listing, newest};

use crate::cli::UpdateVariant;

#[cfg(test)]
#[path = "update_cmd_tests.rs"]
mod update_cmd_tests;

pub fn run(check: bool, variant: Option<UpdateVariant>, config: &Config) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("failed to create tokio runtime")?;
    rt.block_on(update(check, variant, config, &mut std::io::stdout()))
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
    config: &Config,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let variant = variant_of(asked);
    let current = pled_harness_update::CURRENT_VERSION;
    let client = pled_harness_update::http_client(config.provider.proxy.as_deref())
        .map_err(anyhow::Error::msg)
        .with_context(|| t!("cli-update-http-client-failed"))?;
    let releases = fetch_listing(&client, &config.update.base_url)
        .await
        .with_context(|| t!("cli-update-listing-failed"))?;
    writeln!(
        out,
        "{}",
        t!("cli-update-current", version = current, variant = variant)
    )?;
    let Some(release) = newest(&releases, variant) else {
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
    if !version_newer(&release.version, current) {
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
    let done = pled_harness_update::install(&client, &config.update.base_url, release, &exe)
        .await
        .map_err(|err: UpdateError| {
            anyhow::anyhow!(t!("cli-update-install-failed", error = err.to_string()))
        })?;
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
