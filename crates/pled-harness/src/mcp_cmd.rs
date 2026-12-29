//! `pled mcp`: manage Model Context Protocol servers in config.toml.

use std::io::Write;
use std::path::PathBuf;

use anyhow::{Context, bail};
use pled_harness_client::{Client, ClientEvent, ClientOptions};
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_types::{Event, LoginStage, Reply, Request};
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value, value};

use crate::cli::McpAction;
use crate::cli::mcp_call;

#[cfg(test)]
mod mcp_cmd_tests;

#[derive(Debug, Default)]
pub struct AddArgs {
    pub name: String,
    pub cmd: Option<String>,
    pub url: Option<String>,
    pub headers: Vec<String>,
    pub env: Vec<String>,
    pub lazy: bool,
    pub no_lazy: bool,
}

pub fn run(
    action: Option<McpAction>,
    socket: Option<PathBuf>,
    paths: &Paths,
) -> anyhow::Result<()> {
    match action.unwrap_or(McpAction::List) {
        // Inside a session the model's list: what its pool reaches.
        McpAction::List => match mcp_call::SessionEnv::from_env() {
            Some(env) => mcp_call::run(&env, pled_harness_types::McpCliOp::List, paths),
            None => list(paths, &mut std::io::stdout()),
        },
        McpAction::Describe { server, tool } => {
            let env = mcp_call::SessionEnv::require()?;
            mcp_call::run(
                &env,
                pled_harness_types::McpCliOp::Describe { server, tool },
                paths,
            )
        }
        McpAction::Call { server, tool, json } => {
            let env = mcp_call::SessionEnv::require()?;
            let args = mcp_call::call_args(json.as_deref(), mcp_call::read_stdin()?)?;
            mcp_call::run(
                &env,
                pled_harness_types::McpCliOp::Call { server, tool, args },
                paths,
            )
        }
        McpAction::Add {
            name,
            cmd,
            url,
            headers,
            env,
            lazy,
            no_lazy,
        } => {
            let args = AddArgs {
                name,
                cmd,
                url,
                headers,
                env,
                lazy,
                no_lazy,
            };
            add(args, paths, &mut std::io::stdout())
        }
        McpAction::Remove { name } => remove(&name, paths, &mut std::io::stdout()),
        McpAction::Auth { server } => run_auth(&server, socket, paths),
        McpAction::Logout { server } => run_logout(&server, socket, paths),
    }
}

fn run_auth(server: &str, socket: Option<PathBuf>, paths: &Paths) -> anyhow::Result<()> {
    let server = server.trim();
    if server.is_empty() {
        bail!("MCP server name must not be empty");
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;
    let expected = format!("mcp:{server}");
    let paths = paths.clone();
    rt.block_on(async move {
        let mut client_opts = ClientOptions::new(paths, pled_harness_config::APP_VERSION);
        client_opts.socket = socket;
        client_opts.spawn_daemon = true;

        let (client, mut events_rx) = Client::connect(client_opts)
            .await
            .context("failed to connect to daemon")?;
        let reply = client
            .request(Request::McpAuth {
                server: server.to_string(),
            })
            .await
            .context("MCP auth request failed")?;
        match reply {
            Reply::Ok => {}
            Reply::Error { message } => bail!("MCP auth failed: {message}"),
            other => bail!("unexpected daemon reply: {other:?}"),
        }

        while let Some(client_ev) = events_rx.recv().await {
            match client_ev {
                ClientEvent::Event {
                    event: Event::LoginProgress { provider, stage },
                    ..
                } if provider == expected => match stage {
                    LoginStage::OpenUrl { url, opened } => {
                        if opened {
                            println!("Opened browser for {server}: {url}");
                        } else {
                            println!("Open this URL to authenticate {server}:\n{url}");
                        }
                    }
                    LoginStage::Waiting => println!("Waiting for {server} authorization..."),
                    LoginStage::Exchanging => println!("Exchanging authorization code..."),
                    LoginStage::Done { label } => {
                        println!("Authenticated MCP server '{server}' ({label}).");
                        return Ok(());
                    }
                    LoginStage::Failed { message } => {
                        bail!("MCP auth for '{server}' failed: {message}");
                    }
                },
                ClientEvent::Disconnected { reason, .. } => {
                    bail!("daemon disconnected during MCP auth: {reason}");
                }
                _ => {}
            }
        }
        bail!("connection closed before MCP auth completed");
    })
}

fn run_logout(server: &str, socket: Option<PathBuf>, paths: &Paths) -> anyhow::Result<()> {
    let server = server.trim();
    if server.is_empty() {
        bail!("MCP server name must not be empty");
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;
    let paths = paths.clone();
    rt.block_on(async move {
        let mut client_opts = ClientOptions::new(paths, pled_harness_config::APP_VERSION);
        client_opts.socket = socket;
        client_opts.spawn_daemon = true;

        let (client, _events_rx) = Client::connect(client_opts)
            .await
            .context("failed to connect to daemon")?;
        let reply = client
            .request(Request::McpLogout {
                server: server.to_string(),
            })
            .await
            .context("MCP logout request failed")?;
        match reply {
            Reply::Ok => {
                println!("Signed out of MCP server '{server}'.");
                Ok(())
            }
            Reply::Error { message } => bail!("MCP logout failed: {message}"),
            other => bail!("unexpected daemon reply: {other:?}"),
        }
    })
}

pub fn list(paths: &Paths, out: &mut impl Write) -> anyhow::Result<()> {
    let config =
        pled_harness_config::load(paths).with_context(|| t!("cli-mcp-load-config-failed"))?;
    writeln!(
        out,
        "{:<16}  {:<9}  {:<32}  {:<7}  {}",
        t!("cli-mcp-col-name"),
        t!("cli-mcp-col-transport"),
        t!("cli-mcp-col-command"),
        t!("cli-mcp-col-enabled"),
        t!("cli-mcp-col-lazy")
    )?;
    for (name, srv) in &config.mcp.servers {
        let (transport, target) = if let Some(url) = &srv.url
            && !url.trim().is_empty()
        {
            ("http", url.clone())
        } else {
            let cmd = if srv.args.is_empty() {
                srv.command.clone()
            } else {
                format!("{} {}", srv.command, srv.args.join(" "))
            };
            ("stdio", cmd)
        };
        writeln!(
            out,
            "{:<16}  {:<9}  {:<32}  {:<7}  {}",
            name, transport, target, srv.enabled, srv.lazy
        )?;
    }
    Ok(())
}

pub fn add(args: AddArgs, paths: &Paths, out: &mut impl Write) -> anyhow::Result<()> {
    if args.cmd.is_none() && args.url.is_none() {
        bail!("{}", t!("cli-mcp-need-cmd-or-url"));
    }
    if args.cmd.is_some() && args.url.is_some() {
        bail!("{}", t!("cli-mcp-cmd-url-exclusive"));
    }

    let mut parsed_headers = Vec::new();
    for h in &args.headers {
        let (k, v) = parse_key_val(h).with_context(|| t!("cli-mcp-invalid-header"))?;
        parsed_headers.push((k, v));
    }

    let mut parsed_env = Vec::new();
    for e in &args.env {
        let (k, v) = parse_key_val(e).with_context(|| t!("cli-mcp-invalid-env"))?;
        parsed_env.push((k, v));
    }

    let config_path = paths.config_file();
    let mut doc = if config_path.exists() {
        let content = std::fs::read_to_string(&config_path).with_context(|| {
            t!(
                "cli-mcp-read-failed",
                path = config_path.display().to_string()
            )
        })?;
        content.parse::<DocumentMut>().with_context(|| {
            t!(
                "cli-mcp-parse-failed",
                path = config_path.display().to_string()
            )
        })?
    } else {
        DocumentMut::new()
    };

    if !doc.contains_key("mcp") {
        let mut t = Table::new();
        t.set_implicit(true);
        doc["mcp"] = Item::Table(t);
    }
    let mcp = doc["mcp"]
        .as_table_mut()
        .ok_or_else(|| anyhow::anyhow!("{}", t!("cli-mcp-not-table")))?;

    if !mcp.contains_key("servers") {
        let mut t = Table::new();
        t.set_implicit(true);
        mcp["servers"] = Item::Table(t);
    }
    let servers = mcp["servers"]
        .as_table_mut()
        .ok_or_else(|| anyhow::anyhow!("{}", t!("cli-mcp-servers-not-table")))?;

    let is_update = servers.contains_key(&args.name);
    if !is_update {
        servers.insert(&args.name, Item::Table(Table::new()));
    }
    let srv = servers[&args.name]
        .as_table_mut()
        .ok_or_else(|| anyhow::anyhow!("{}", t!("cli-mcp-server-not-table", name = &args.name)))?;

    if let Some(ref cmd_str) = args.cmd {
        let parts = shlex::split(cmd_str)
            .ok_or_else(|| anyhow::anyhow!("{}", t!("cli-mcp-parse-cmd-failed")))?;
        if parts.is_empty() {
            bail!("{}", t!("cli-mcp-empty-cmd"));
        }
        let command = &parts[0];
        let cmd_args = &parts[1..];

        srv.remove("url");
        srv.remove("headers");
        srv.insert("command", value(command.clone()));
        let mut arr = Array::new();
        for a in cmd_args {
            arr.push(a.as_str());
        }
        srv.insert("args", Item::Value(Value::Array(arr)));
        if !parsed_env.is_empty() {
            let mut env_tbl = InlineTable::new();
            for (k, v) in parsed_env {
                env_tbl.insert(k, Value::from(v));
            }
            srv.insert("env", Item::Value(Value::InlineTable(env_tbl)));
        }
    } else if let Some(ref url_str) = args.url {
        srv.remove("command");
        srv.remove("args");
        srv.remove("env");
        srv.insert("url", value(url_str.clone()));
        if !parsed_headers.is_empty() {
            let mut hdr_tbl = InlineTable::new();
            for (k, v) in parsed_headers {
                hdr_tbl.insert(k, Value::from(v));
            }
            srv.insert("headers", Item::Value(Value::InlineTable(hdr_tbl)));
        }
    }

    let lazy_val = if args.no_lazy {
        false
    } else if args.lazy {
        true
    } else {
        srv.get("lazy").and_then(|v| v.as_bool()).unwrap_or(true)
    };
    srv.insert("lazy", value(lazy_val));

    if let Some(parent) = config_path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| t!("cli-mcp-mkdir-failed", path = parent.display().to_string()))?;
    }
    std::fs::write(&config_path, doc.to_string()).with_context(|| {
        t!(
            "cli-mcp-write-failed",
            path = config_path.display().to_string()
        )
    })?;

    if is_update {
        writeln!(out, "{}", t!("cli-mcp-updated", name = &args.name))?;
    } else {
        writeln!(out, "{}", t!("cli-mcp-added", name = &args.name))?;
    }
    Ok(())
}

pub fn remove(name: &str, paths: &Paths, out: &mut impl Write) -> anyhow::Result<()> {
    let config_path = paths.config_file();
    if !config_path.exists() {
        bail!("{}", t!("cli-mcp-not-found", name = name));
    }
    let content = std::fs::read_to_string(&config_path).with_context(|| {
        t!(
            "cli-mcp-read-failed",
            path = config_path.display().to_string()
        )
    })?;
    let mut doc: DocumentMut = content.parse::<DocumentMut>().with_context(|| {
        t!(
            "cli-mcp-parse-failed",
            path = config_path.display().to_string()
        )
    })?;

    let removed = doc
        .get_mut("mcp")
        .and_then(|m| m.as_table_mut())
        .and_then(|m| m.get_mut("servers"))
        .and_then(|s| s.as_table_mut())
        .and_then(|s| s.remove(name));

    if removed.is_none() {
        bail!("{}", t!("cli-mcp-not-found", name = name));
    }

    std::fs::write(&config_path, doc.to_string()).with_context(|| {
        t!(
            "cli-mcp-write-failed",
            path = config_path.display().to_string()
        )
    })?;

    writeln!(out, "{}", t!("cli-mcp-removed", name = name))?;
    Ok(())
}

fn parse_key_val(s: &str) -> anyhow::Result<(String, String)> {
    let (k, v) = s
        .split_once('=')
        .ok_or_else(|| anyhow::anyhow!("{}", t!("cli-mcp-invalid-kv", pair = s)))?;
    let k = k.trim();
    if k.is_empty() {
        bail!("{}", t!("cli-mcp-empty-kv-key", pair = s));
    }
    Ok((k.to_string(), v.to_string()))
}
