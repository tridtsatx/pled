//! `pled login`: sign in to a model provider.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use anyhow::{Context, bail};
use pled_harness_client::{Client, ClientEvent, ClientOptions};
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_types::{AuthState, Event, LoginStage, ProviderAuthInfo, Reply, Request};

pub fn run(
    provider: Option<String>,
    list: bool,
    socket: Option<PathBuf>,
    paths: Paths,
) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;

    rt.block_on(async move {
        let mut client_opts = ClientOptions::new(paths, pled_harness_config::APP_VERSION);
        client_opts.socket = socket;
        client_opts.spawn_daemon = true;

        let (client, mut events_rx) = Client::connect(client_opts)
            .await
            .with_context(|| t!("cli-login-connect-failed"))?;

        if list {
            return list_providers(&client).await;
        }

        let provider_id = match provider {
            Some(id) if !id.trim().is_empty() => id.trim().to_string(),
            _ => {
                let providers = fetch_providers(&client).await?;
                if providers.is_empty() {
                    println!("{}", t!("cli-login-no-providers"));
                    return Ok(());
                }
                println!("{}", t!("cli-login-select-prompt"));
                for (i, p) in providers.iter().enumerate() {
                    let status = format_status(&p.state);
                    println!(
                        "  {}. {} ({}) [{}] - {status}",
                        i + 1,
                        p.display_name,
                        p.id,
                        p.auth_kind
                    );
                }
                print!("{} ", t!("cli-login-enter-number", max = providers.len()));
                std::io::stdout()
                    .flush()
                    .context(t!("cli-io-flush-stdout"))?;

                let mut input = String::new();
                let stdin = std::io::stdin();
                stdin
                    .lock()
                    .read_line(&mut input)
                    .context(t!("cli-io-read-stdin"))?;
                let trimmed = input.trim();
                let chosen_idx = match trimmed.parse::<usize>() {
                    Ok(n) if n >= 1 && n <= providers.len() => n - 1,
                    _ => {
                        if let Some(pos) = providers
                            .iter()
                            .position(|p| p.id.eq_ignore_ascii_case(trimmed))
                        {
                            pos
                        } else {
                            bail!("{}", t!("cli-login-invalid-selection", input = trimmed));
                        }
                    }
                };
                providers[chosen_idx].id.clone()
            }
        };

        // Send login request
        let reply = client
            .request(Request::Login {
                provider: provider_id.clone(),
            })
            .await
            .with_context(|| t!("cli-login-request-failed"))?;

        match reply {
            Reply::Ok => {}
            Reply::Error { message } => {
                bail!("{}", t!("cli-login-daemon-error", message = message))
            }
            other => bail!(
                "{}",
                t!("cli-unexpected-reply", reply = format!("{other:?}"))
            ),
        }

        // Await login progress events
        while let Some(client_ev) = events_rx.recv().await {
            match client_ev {
                ClientEvent::Event {
                    event: Event::LoginProgress { provider: p, stage },
                    ..
                } if p == provider_id => match stage {
                    LoginStage::OpenUrl { url, opened } => {
                        if opened {
                            println!("{}", t!("cli-login-opened-browser", url = url));
                        } else {
                            println!("{}\n{url}", t!("cli-login-open-url"));
                        }
                    }
                    LoginStage::Waiting => {
                        println!("{}", t!("cli-login-waiting"));
                    }
                    LoginStage::Exchanging => {
                        println!("{}", t!("cli-login-exchanging"));
                    }
                    LoginStage::Done { label } => {
                        println!(
                            "{}",
                            t!("cli-login-done", provider = &provider_id, label = label)
                        );
                        return Ok(());
                    }
                    LoginStage::Failed { message } => {
                        bail!(
                            "{}",
                            t!(
                                "cli-login-failed",
                                provider = &provider_id,
                                message = message
                            )
                        );
                    }
                },
                ClientEvent::Disconnected { reason, .. } => {
                    bail!("{}", t!("cli-login-disconnected", reason = reason));
                }
                _ => {}
            }
        }

        bail!("{}", t!("cli-login-connection-closed"));
    })
}

async fn fetch_providers(client: &Client) -> anyhow::Result<Vec<ProviderAuthInfo>> {
    let reply = client
        .request(Request::ListAuth)
        .await
        .with_context(|| t!("cli-login-list-failed"))?;

    match reply {
        Reply::AuthStatus { providers } => Ok(providers),
        Reply::Error { message } => bail!("{}", t!("cli-login-daemon-error", message = message)),
        other => bail!(
            "{}",
            t!("cli-unexpected-reply", reply = format!("{other:?}"))
        ),
    }
}

async fn list_providers(client: &Client) -> anyhow::Result<()> {
    let providers = fetch_providers(client).await?;
    if providers.is_empty() {
        println!("{}", t!("cli-login-no-providers"));
        return Ok(());
    }

    println!(
        "{:<16}  {:<24}  {:<10}  {}",
        "id",
        t!("cli-login-col-name"),
        t!("cli-login-col-kind"),
        t!("cli-login-col-status")
    );
    for p in providers {
        let status = format_status(&p.state);
        let status_str = if let Some(ref active) = p.active {
            t!("cli-login-status-active", status = status, active = active)
        } else {
            status
        };
        println!(
            "{:<16}  {:<24}  {:<10}  {}",
            p.id, p.display_name, p.auth_kind, status_str
        );
    }
    Ok(())
}

fn format_status(state: &AuthState) -> String {
    match state {
        AuthState::Configured => t!("cli-login-status-configured"),
        AuthState::NeedsAttention { reason } => {
            t!("cli-login-status-needs-attention", reason = reason)
        }
        AuthState::NotConfigured => t!("cli-login-status-not-configured"),
    }
}
