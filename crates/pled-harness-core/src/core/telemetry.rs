//! The daemon side of opt-in telemetry: the `Telemetry*` requests of the Privacy
//! settings and `/telemetry`, and applying `[telemetry]` when the config is reloaded.
//! Counting itself is `crate::telemetry`; the service is `pled_harness_telemetry`'s.

use pled_harness_telemetry::Telemetry;
use pled_harness_types::{Config, Reply, Request};

use super::Core;

fn error(message: impl ToString) -> Reply {
    Reply::Error {
        message: message.to_string(),
    }
}

impl Core {
    pub(crate) async fn handle_telemetry(&self, req: &Request) -> Option<Reply> {
        let Some(telemetry) = pled_harness_telemetry::get() else {
            return Some(error("telemetry is not available in this daemon"));
        };
        let done = match req {
            Request::TelemetryStatus => Ok(()),
            Request::TelemetrySetEnabled { enabled } => self.set_telemetry(telemetry, *enabled),
            Request::TelemetryNewId => telemetry.new_id().map_err(|e| e.to_string()),
            Request::TelemetryDeleteData => {
                telemetry.delete_remote().await.map_err(|e| e.to_string())
            }
            _ => return None,
        };
        Some(match done {
            Ok(()) => Reply::TelemetryStatus(Box::new(telemetry.status())),
            Err(message) => error(message),
        })
    }

    /// Switches telemetry and writes `[telemetry] enabled`, so the choice survives a
    /// restart; the config watcher's reload then finds nothing to change.
    fn set_telemetry(&self, telemetry: &'static Telemetry, enabled: bool) -> Result<(), String> {
        let before = telemetry.is_enabled();
        telemetry
            .set_enabled(enabled, pled_harness_telemetry::now_secs())
            .map_err(|e| e.to_string())?;
        let saved = pled_harness_config::update_config_value(
            &self.deps.paths,
            "telemetry.enabled",
            pled_harness_config::toml::Value::Boolean(enabled),
        );
        if let Err(err) = saved {
            // The file is the source of truth: do not leave the process saying otherwise.
            let _ = telemetry.set_enabled(before, pled_harness_telemetry::now_secs());
            return Err(format!("cannot write the config: {err}"));
        }
        pled_harness_telemetry::kick(telemetry);
        Ok(())
    }

    /// Applies `[telemetry]` of a (re)loaded config.
    pub(crate) fn apply_telemetry_config(&self, config: &Config) {
        let Some(telemetry) = pled_harness_telemetry::get() else {
            return;
        };
        let applied = telemetry.apply(
            &config.telemetry,
            config.provider.proxy.as_deref(),
            pled_harness_telemetry::now_secs(),
        );
        if let Err(err) = applied {
            log::warn!("telemetry: {err}");
        }
    }
}
