use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use log::{LevelFilter, Log, Metadata, Record};
use pled_harness_relay::config::{Cli, Command, Config, probe_addr};
use pled_harness_sys::{ShutdownReason, ShutdownSignals};
use tokio::net::TcpListener;

/// Minimal stderr logger; `PLED_RELAY_LOG` = error|warn|info|debug (default info).
struct Stderr;

impl Log for Stderr {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }
    fn log(&self, r: &Record) {
        eprintln!("{} {}", r.level(), r.args());
    }
    fn flush(&self) {}
}

fn init_log() {
    let level = std::env::var("PLED_RELAY_LOG")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(LevelFilter::Info);
    if log::set_logger(&Stderr).is_ok() {
        log::set_max_level(level);
    }
}

/// `GET /healthz` over a plain socket: the image has no curl.
fn healthcheck(cfg: &Config) -> bool {
    let probe = || -> std::io::Result<bool> {
        let mut s = TcpStream::connect_timeout(&probe_addr(cfg.bind), Duration::from_secs(2))?;
        s.set_read_timeout(Some(Duration::from_secs(2)))?;
        s.write_all(b"GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut head = [0u8; 12];
        s.read_exact(&mut head)?;
        Ok(&head == b"HTTP/1.1 200" || &head == b"HTTP/1.0 200")
    };
    probe().unwrap_or(false)
}

#[tokio::main]
async fn main() -> ExitCode {
    init_log();
    let cli = Cli::parse();
    let cfg = match Config::try_from(&cli) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("pled-relay: {e}");
            return ExitCode::from(2);
        }
    };
    if let Some(Command::Healthcheck) = cli.command {
        let ok = tokio::task::spawn_blocking(move || healthcheck(&cfg))
            .await
            .unwrap_or(false);
        return if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let listener = match TcpListener::bind(cfg.bind).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("pled-relay: cannot bind {}: {e}", cfg.bind);
            return ExitCode::FAILURE;
        }
    };
    log::info!("pled-relay listening on {}", cfg.bind);
    let stop = async {
        let Ok(mut signals) =
            ShutdownSignals::install(&[ShutdownReason::Terminate, ShutdownReason::Interrupt])
        else {
            return std::future::pending().await;
        };
        signals.recv().await;
        log::info!("shutting down");
    };
    match pled_harness_relay::serve(listener, cfg, stop).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pled-relay: {e}");
            ExitCode::FAILURE
        }
    }
}
