//! `pled setup`: apply a shared setup file (`pled setup <file|https-url>`) or
//! write one (`pled setup create`). Format, validation and apply logic live in
//! `pled-harness-setup`; this module does the terminal side: prompts, passphrase input
//! without echo, the daemon connection and printing.

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Subcommand;
use pled_harness_auth::store::AuthStore;
use pled_harness_client::{Client, ClientOptions};
use pled_harness_config::Paths;
use pled_harness_i18n::t;
use pled_harness_setup::{
    ApplyChoices, Bundle, CreateOptions, Defaults, MIN_PASSPHRASE_CHARS, ModelsPolicy, Outcome,
    Source, allowlist_conflict, model_conflict,
};
use pled_harness_types::Config;

#[derive(Subcommand, Debug, PartialEq)]
pub enum SetupAction {
    /// Write a setup file with the credentials of the chosen providers (API-key
    /// providers and `devin`; other OAuth and CLI sign-ins are personal and refused).
    Create {
        /// Provider whose stored credential goes into the file (repeatable).
        #[arg(long = "provider", value_name = "ID")]
        providers: Vec<String>,

        /// Default model to set on the other machine, provider/model.
        #[arg(long, value_name = "MODEL")]
        model: Option<String>,

        /// Restrict available models on the other machine to these routes
        /// (`provider/model` or `provider/*`, repeatable).
        #[arg(long = "allow-model", value_name = "MODEL")]
        allow_models: Vec<String>,

        /// Default reasoning effort to set (low, medium, high, xhigh, max).
        #[arg(long, value_name = "EFFORT")]
        effort: Option<String>,

        /// Include this machine's theme, show-thinking and vim settings.
        #[arg(long)]
        with_ui: bool,

        /// Encrypt the file with a passphrase (asked for twice, not echoed).
        #[arg(long)]
        password: bool,

        /// Output file (created readable by you only; never overwritten).
        #[arg(short = 'o', long, value_name = "FILE", default_value = pled_harness_setup::DEFAULT_FILE_NAME)]
        output: PathBuf,
    },
}

/// `pled setup [create …] [FILE|URL] [--yes]`; clap guarantees one of the two.
pub fn run(
    action: Option<SetupAction>,
    source: Option<String>,
    yes: bool,
    socket: PathBuf,
    paths: Paths,
    config: &Config,
) -> anyhow::Result<()> {
    match (action, source) {
        (Some(action), _) => run_create(action, &paths, config),
        (None, Some(source)) => run_apply(&source, yes, socket, paths, config),
        (None, None) => bail!("{}", t!("cli-setup-missing-arg")),
    }
}

fn run_create(action: SetupAction, paths: &Paths, config: &Config) -> anyhow::Result<()> {
    let SetupAction::Create {
        providers,
        model,
        allow_models,
        effort,
        with_ui,
        password,
        output,
    } = action;
    let effort = super::parse_effort_override(effort.as_deref())?;
    let defaults = (model.is_some() || effort.is_some()).then_some(Defaults { model, effort });
    let models = (!allow_models.is_empty()).then_some(ModelsPolicy {
        allowed: allow_models,
    });
    let mut opts = CreateOptions {
        providers,
        defaults,
        models,
        ui: with_ui.then(|| pled_harness_setup::current_ui(config)),
        ..CreateOptions::default()
    };
    let renames = pled_harness_setup::export_custom_as_builtin(&mut opts, config, |url| {
        pled_harness_provider::builtin_for_base_url(url).map(|b| b.id)
    });
    for (custom, builtin) in &renames {
        eprintln!(
            "{}",
            t!(
                "cli-setup-custom-renamed",
                custom = custom.to_string(),
                builtin = builtin.to_string()
            )
        );
    }
    if output.exists() {
        bail!(
            "{}",
            t!(
                "cli-setup-output-exists",
                file = output.display().to_string()
            )
        );
    }
    // Build (and so validate) before asking for a passphrase.
    let store = AuthStore::load_from(paths.auth_file())
        .with_context(|| t!("cli-setup-read-creds-failed"))?;
    let bundle = pled_harness_setup::build_bundle(&store, &opts)?;
    let text = bundle.to_toml()?;
    let text = if password {
        pled_harness_setup::encrypt(&text, &ask_new_passphrase()?)?
    } else {
        text
    };
    pled_harness_setup::write_private(&output, &text, false)?;

    let shown = output.display().to_string();
    print!("{}", describe_created(&bundle));
    println!("{}", t!("cli-setup-wrote", file = &shown));
    if bundle.providers.iter().any(|p| p.id == "devin") {
        eprintln!("{}", t!("cli-setup-devin-warning", file = &shown));
    }
    if password {
        println!("{}", t!("cli-setup-encrypted-note"));
    } else {
        eprintln!("{}", t!("cli-setup-plaintext-warning", file = &shown));
    }
    println!("{}", t!("cli-setup-next-machine-hint", file = &shown));
    Ok(())
}

/// One line per item, keys masked.
fn describe_created(bundle: &Bundle) -> String {
    pled_harness_setup::render_summary(bundle, None).replacen(
        "This setup will:",
        &t!("cli-setup-file-will"),
        1,
    )
}

fn run_apply(
    source: &str,
    yes: bool,
    socket: PathBuf,
    paths: Paths,
    config: &Config,
) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t!("cli-runtime-create-failed"))?;

    let text = match Source::detect(source)? {
        Source::Path(path) => pled_harness_setup::read_path(&path)?,
        Source::Url(url) => {
            eprintln!("{}", t!("cli-setup-downloading", url = url.to_string()));
            rt.block_on(pled_harness_setup::fetch(
                &url,
                config.provider.proxy.as_deref(),
            ))?
        }
    };
    let text = if pled_harness_setup::is_encrypted(&text) {
        let passphrase = read_secret(&format!("{} ", t!("cli-setup-passphrase-prompt")))?;
        pled_harness_setup::decrypt(&text, &passphrase)?
    } else {
        text
    };
    let bundle = Bundle::parse(&text)?;

    let current = pled_harness_setup::current_defaults(&paths, config).model;
    print!(
        "{}",
        pled_harness_setup::render_summary_with_context(
            &bundle,
            current.as_deref(),
            &config.provider.allowed_models,
        )
    );
    if !yes && !confirm(&format!("{} ", t!("cli-setup-confirm-apply")))? {
        println!("{}", t!("cli-setup-nothing-changed"));
        return Ok(());
    }
    let replace_model = match model_conflict(&bundle, current.as_deref()) {
        Some(current) if !yes => confirm(&format!(
            "{} ",
            t!("cli-setup-confirm-replace-model", model = current)
        ))?,
        Some(_) | None => true,
    };
    let replace_allowlist = match allowlist_conflict(&bundle, &config.provider.allowed_models) {
        Some(current) if !yes => confirm(&format!(
            "{} ",
            t!(
                "cli-setup-confirm-replace-allowlist",
                models = current.join(", ")
            )
        ))?,
        Some(_) | None => true,
    };
    let choices = ApplyChoices {
        replace_model,
        replace_allowlist,
    };

    let reports = rt.block_on(async {
        // Only keys need the daemon; an unreachable one fails those items, not the rest.
        let client = if bundle.providers.is_empty() {
            Err("not needed".to_owned())
        } else {
            let mut opts = ClientOptions::new(paths.clone(), pled_harness_config::APP_VERSION);
            opts.socket = Some(socket);
            opts.spawn_daemon = true;
            Client::connect(opts)
                .await
                .map_err(|e| t!("cli-setup-daemon-unreachable", error = e.to_string()))
        };
        pled_harness_setup::apply(&bundle, &paths, choices, async |request| match &client {
            Ok((client, _events)) => client.request(request).await.map_err(|e| e.to_string()),
            Err(message) => Err(message.clone()),
        })
        .await
    });

    print!("{}", pled_harness_setup::render_report(&reports));
    let failed = reports
        .iter()
        .filter(|r| r.outcome == Outcome::Failed)
        .count();
    if failed > 0 {
        bail!("{}", t!("cli-setup-items-failed", count = failed));
    }
    println!("{}", t!("cli-setup-done"));
    Ok(())
}

/// Ask twice, refuse a short or mismatched passphrase.
fn ask_new_passphrase() -> anyhow::Result<String> {
    let first = read_secret(&format!("{} ", t!("cli-setup-new-passphrase-prompt")))?;
    if first.chars().count() < MIN_PASSPHRASE_CHARS {
        bail!(
            "{}",
            t!("cli-setup-passphrase-too-short", min = MIN_PASSPHRASE_CHARS)
        );
    }
    if read_secret(&format!("{} ", t!("cli-setup-repeat-passphrase-prompt")))? != first {
        bail!("{}", t!("cli-setup-passphrase-mismatch"));
    }
    Ok(first)
}

/// `[y/N]` on stdin; end of input means no.
fn confirm(prompt: &str) -> anyhow::Result<bool> {
    print!("{prompt}");
    std::io::stdout()
        .flush()
        .context(t!("cli-io-flush-stdout"))?;
    let mut answer = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut answer)
        .context(t!("cli-io-read-stdin"))?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

/// Read a secret without echo. A terminal is put in raw mode for the duration
/// (Esc or Ctrl+C cancels); piped stdin is read as one line, for scripts.
fn read_secret(prompt: &str) -> anyhow::Result<String> {
    use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

    eprint!("{prompt}");
    std::io::stderr()
        .flush()
        .context(t!("cli-io-flush-stderr"))?;
    if !std::io::stdin().is_terminal() {
        let mut line = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut line)
            .context(t!("cli-io-read-stdin"))?;
        return Ok(line.trim_end_matches(['\r', '\n']).to_owned());
    }

    /// Leaves raw mode on every exit path, errors included.
    struct RawMode;
    impl Drop for RawMode {
        fn drop(&mut self) {
            let _ = crossterm::terminal::disable_raw_mode();
        }
    }
    crossterm::terminal::enable_raw_mode().context("cannot switch the terminal to raw mode")?;
    let raw = RawMode;
    let mut secret = String::new();
    let outcome = loop {
        let Event::Key(key) = event::read().context("read the terminal")? else {
            continue;
        };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Enter => break Ok(()),
            KeyCode::Esc => break Err(()),
            KeyCode::Char('c' | 'd') if ctrl => break Err(()),
            KeyCode::Backspace => {
                secret.pop();
            }
            KeyCode::Char(c) if !ctrl => secret.push(c),
            _ => {}
        }
    };
    drop(raw);
    eprintln!();
    match outcome {
        Ok(()) => Ok(secret),
        Err(()) => bail!("{}", t!("cli-setup-cancelled")),
    }
}
