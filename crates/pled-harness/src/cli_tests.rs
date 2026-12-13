#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clap::Parser;
    use pled_harness_types::{
        Attach, Effort, Mode, ModelRoute, PROMPT_MAX_BYTES, Request, SessionId,
    };

    use crate::cli::{
        Cli, Command, DaemonAction, McpAction, PluginsAction, RemoteAction, ServiceAction,
        SessionsAction, SetupAction, build_attach, has_display_env, override_requests,
        parse_effort_override, parse_mode_override, parse_model_override, resolve_prompt,
    };

    #[test]
    fn parse_default_empty() {
        let cli = Cli::try_parse_from(["pled"]).expect("should parse empty args");
        assert!(cli.prompt.is_none());
        assert!(cli.session.is_none());
        assert!(cli.model.is_none());
        assert!(cli.effort.is_none());
        assert!(cli.mode.is_none());
        assert!(cli.dir.is_none());
        assert!(cli.socket.is_none());
        assert!(cli.command.is_none());
    }

    #[test]
    fn measurements_is_not_sent_as_a_prompt() {
        let cli = Cli::try_parse_from(["pled", "measurements"]).unwrap();
        assert!(cli.prompt.is_none());
        assert!(matches!(cli.command, Some(Command::Measurements)));
        assert!(Cli::try_parse_from(["pled", "measurements", "extra"]).is_err());
    }

    #[test]
    fn shell_worker_is_callable_but_hidden() {
        let cli =
            Cli::try_parse_from(["pled", "shell-worker", "-c", "exit 23"]).expect("shell worker");
        assert!(
            matches!(cli.command, Some(Command::ShellWorker { command }) if command == "exit 23")
        );
        use clap::CommandFactory;
        assert!(
            !Cli::command()
                .render_help()
                .to_string()
                .contains("shell-worker")
        );
    }

    #[test]
    fn calibrate_is_hidden_and_takes_a_route_with_its_switches() {
        let cli = Cli::try_parse_from([
            "pled",
            "calibrate",
            "anthropic/claude-opus-5-5",
            "--ttl",
            "--quality",
            "--out",
            "/tmp/cal",
            "--tokens",
            "32000",
        ])
        .expect("calibrate");
        let Some(Command::Calibrate {
            route,
            ttl: true,
            quality: true,
            out: Some(out),
            tokens: 32_000,
            window: None,
            seeds: 3,
            max_output: 16,
        }) = cli.command
        else {
            panic!("expected calibrate, got {:?}", cli.command);
        };
        assert_eq!(route, "anthropic/claude-opus-5-5");
        assert_eq!(out, std::path::PathBuf::from("/tmp/cal"));

        use clap::CommandFactory;
        let help = Cli::command().render_help().to_string();
        assert!(
            !help.contains("calibrate"),
            "a developer tool stays out of --help"
        );
    }

    #[test]
    fn parse_setup_apply_and_create() {
        let cli = Cli::try_parse_from(["pled", "setup", "https://x.dev/s.toml", "--yes"])
            .expect("setup apply");
        let Some(Command::Setup {
            action: None,
            source: Some(source),
            yes: true,
        }) = cli.command
        else {
            panic!("expected setup apply, got {:?}", cli.command);
        };
        assert_eq!(source, "https://x.dev/s.toml");

        let cli = Cli::try_parse_from([
            "pled",
            "setup",
            "create",
            "--provider",
            "opencode-go",
            "--provider",
            "zai",
            "--model",
            "opencode-go/kimi-k2.5",
            "--effort",
            "high",
            "--with-ui",
            "--password",
            "-o",
            "out.toml",
        ])
        .expect("setup create");
        let Some(Command::Setup {
            action: Some(action),
            source: None,
            yes: false,
        }) = cli.command
        else {
            panic!("expected setup create, got {:?}", cli.command);
        };
        assert_eq!(
            action,
            SetupAction::Create {
                providers: vec!["opencode-go".into(), "zai".into()],
                model: Some("opencode-go/kimi-k2.5".into()),
                allow_models: vec![],
                effort: Some("high".into()),
                with_ui: true,
                password: true,
                output: PathBuf::from("out.toml"),
            }
        );

        let devin_cli = Cli::try_parse_from([
            "pled",
            "setup",
            "create",
            "--provider",
            "devin",
            "--model",
            "devin/swe-2-1",
            "--allow-model",
            "devin/swe-2-1",
        ])
        .expect("setup create with devin and allow-model");
        assert!(matches!(
            devin_cli.command,
            Some(Command::Setup {
                action: Some(SetupAction::Create {
                    ref providers,
                    ref allow_models,
                    password: false,
                    ..
                }),
                ..
            }) if providers == &["devin"] && allow_models == &["devin/swe-2-1"]
        ));

        let cli = Cli::try_parse_from(["pled", "setup", "create", "--provider", "zai"])
            .expect("setup create defaults");
        assert!(matches!(
            cli.command,
            Some(Command::Setup {
                action: Some(SetupAction::Create { ref output, password: false, .. }),
                ..
            }) if output == &PathBuf::from("pled-setup.toml")
        ));

        assert!(Cli::try_parse_from(["pled", "setup"]).is_err());
        assert!(Cli::try_parse_from(["pled", "setup", "file.toml", "create"]).is_err());
    }

    #[test]
    fn parse_default_with_prompt() {
        let cli = Cli::try_parse_from(["pled", "fix this bug"]).expect("should parse prompt");
        assert_eq!(cli.prompt.as_deref(), Some("fix this bug"));
        assert!(cli.command.is_none());
    }

    #[test]
    fn parse_default_with_flags() {
        let cli = Cli::try_parse_from([
            "pled",
            "explain code",
            "--model",
            "bubna/gemini-3.8-flash",
            "--effort",
            "high",
            "--mode",
            "bypass",
            "-C",
            "/tmp",
            "--socket",
            "/tmp/test.sock",
        ])
        .expect("should parse flags");
        assert_eq!(cli.prompt.as_deref(), Some("explain code"));
        assert_eq!(cli.model.as_deref(), Some("bubna/gemini-3.8-flash"));
        assert_eq!(cli.effort.as_deref(), Some("high"));
        assert_eq!(cli.mode.as_deref(), Some("bypass"));
        assert_eq!(cli.dir, Some(PathBuf::from("/tmp")));
        assert_eq!(cli.socket, Some(PathBuf::from("/tmp/test.sock")));
    }

    #[test]
    fn parse_default_with_session_short() {
        let cli = Cli::try_parse_from(["pled", "-s", "pled-12345678-abcd"])
            .expect("should parse session short");
        assert_eq!(cli.session.as_deref(), Some("pled-12345678-abcd"));
        assert!(cli.prompt.is_none());
    }

    #[test]
    fn parse_default_with_session_long() {
        let cli = Cli::try_parse_from(["pled", "--session", "pled-12345678-abcd"])
            .expect("should parse session long");
        assert_eq!(cli.session.as_deref(), Some("pled-12345678-abcd"));
        assert!(cli.prompt.is_none());
    }

    #[test]
    fn parse_default_with_resume() {
        let cli = Cli::try_parse_from(["pled", "--resume", "pled-12345678-abcd"])
            .expect("should parse resume alias");
        assert_eq!(cli.session.as_deref(), Some("pled-12345678-abcd"));
        assert!(cli.prompt.is_none());
    }

    #[test]
    fn help_render_contains_tagline_and_mascot() {
        use clap::CommandFactory;
        let mut cmd = Cli::command();
        let help = cmd.render_help().to_string();
        assert!(help.contains("pled v"));
        assert!(help.contains("a coding agent that eats your backlog"));
        assert!(help.contains("▄▄▄▄▄"));
        assert!(help.contains("-s, --session <ID>"));
        assert!(!help.contains("--resume"));
        assert!(help.contains("tui"));
        assert!(help.contains("serve"));
        assert!(help.contains("run"));
        assert!(help.contains("sessions"));
        assert!(help.contains("mcp"));
        assert!(help.contains("plugins"));
        assert!(help.contains("daemon"));
        assert!(help.contains("login"));
    }

    #[test]
    fn parse_mcp_shapes() {
        let cli = Cli::try_parse_from(["pled", "mcp"]).expect("mcp plain");
        match cli.command {
            Some(Command::Mcp { action }) => {
                assert!(action.is_none());
            }
            other => panic!("expected Mcp empty, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "mcp", "list"]).expect("mcp list");
        match cli.command {
            Some(Command::Mcp {
                action: Some(McpAction::List),
            }) => {}
            other => panic!("expected Mcp List, got {other:?}"),
        }

        let cli = Cli::try_parse_from([
            "pled",
            "mcp",
            "add",
            "my-server",
            "--cmd",
            "echo hello",
            "--lazy",
        ])
        .expect("mcp add stdio");
        match cli.command {
            Some(Command::Mcp {
                action:
                    Some(McpAction::Add {
                        name,
                        cmd,
                        url,
                        headers,
                        env,
                        lazy,
                        no_lazy,
                    }),
            }) => {
                assert_eq!(name, "my-server");
                assert_eq!(cmd.as_deref(), Some("echo hello"));
                assert!(url.is_none());
                assert!(headers.is_empty());
                assert!(env.is_empty());
                assert!(lazy);
                assert!(!no_lazy);
            }
            other => panic!("expected Mcp Add, got {other:?}"),
        }

        let cli = Cli::try_parse_from([
            "pled",
            "mcp",
            "add",
            "remote",
            "--url",
            "http://example.com/sse",
            "--header",
            "Auth=token",
            "--no-lazy",
        ])
        .expect("mcp add http");
        match cli.command {
            Some(Command::Mcp {
                action:
                    Some(McpAction::Add {
                        name,
                        cmd,
                        url,
                        headers,
                        env,
                        lazy,
                        no_lazy,
                    }),
            }) => {
                assert_eq!(name, "remote");
                assert!(cmd.is_none());
                assert_eq!(url.as_deref(), Some("http://example.com/sse"));
                assert_eq!(headers, vec!["Auth=token"]);
                assert!(env.is_empty());
                assert!(!lazy);
                assert!(no_lazy);
            }
            other => panic!("expected Mcp Add, got {other:?}"),
        }

        // Mutual exclusion of --cmd and --url
        assert!(
            Cli::try_parse_from([
                "pled",
                "mcp",
                "add",
                "bad",
                "--cmd",
                "foo",
                "--url",
                "http://bar"
            ])
            .is_err()
        );

        let cli = Cli::try_parse_from(["pled", "mcp", "remove", "my-server"]).expect("mcp remove");
        match cli.command {
            Some(Command::Mcp {
                action: Some(McpAction::Remove { name }),
            }) => {
                assert_eq!(name, "my-server");
            }
            other => panic!("expected Mcp Remove, got {other:?}"),
        }
    }

    #[test]
    fn parse_plugins_shapes() {
        let cli = Cli::try_parse_from(["pled", "plugins"]).expect("plugins plain");
        match cli.command {
            Some(Command::Plugins { action }) => {
                assert!(action.is_none());
            }
            other => panic!("expected Plugins empty, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "plugins", "list"]).expect("plugins list");
        match cli.command {
            Some(Command::Plugins {
                action: Some(PluginsAction::List),
            }) => {}
            other => panic!("expected Plugins List, got {other:?}"),
        }
    }

    #[test]
    fn parse_import_shapes() {
        let cli = Cli::try_parse_from(["pled", "import"]).expect("import plain");
        match cli.command {
            Some(Command::Import {
                from,
                mcp,
                skills,
                apply,
                force,
            }) => {
                assert!(from.is_empty());
                assert!(!mcp);
                assert!(!skills);
                assert!(!apply);
                assert!(!force);
            }
            other => panic!("expected Import empty, got {other:?}"),
        }

        let cli = Cli::try_parse_from([
            "pled", "import", "--from", "claude", "--from", "cursor", "--mcp", "--apply", "--force",
        ])
        .expect("import with flags");
        match cli.command {
            Some(Command::Import {
                from,
                mcp,
                skills,
                apply,
                force,
            }) => {
                assert_eq!(from, vec!["claude", "cursor"]);
                assert!(mcp);
                assert!(!skills);
                assert!(apply);
                assert!(force);
            }
            other => panic!("expected Import, got {other:?}"),
        }
    }

    #[test]
    fn parse_serve_shapes() {
        let cli = Cli::try_parse_from(["pled", "serve"]).expect("serve plain");
        match cli.command {
            Some(Command::Serve { detach, socket }) => {
                assert!(!detach);
                assert!(socket.is_none());
            }
            other => panic!("expected Serve, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "serve", "--detach"]).expect("serve detach");
        match cli.command {
            Some(Command::Serve { detach, socket }) => {
                assert!(detach);
                assert!(socket.is_none());
            }
            other => panic!("expected Serve, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "serve", "--socket", "/tmp/d.sock"])
            .expect("serve socket");
        match cli.command {
            Some(Command::Serve { detach, socket }) => {
                assert!(!detach);
                assert_eq!(socket, Some(PathBuf::from("/tmp/d.sock")));
            }
            other => panic!("expected Serve, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "serve", "--detach", "--socket", "/tmp/d.sock"])
            .expect("serve detach socket");
        match cli.command {
            Some(Command::Serve { detach, socket }) => {
                assert!(detach);
                assert_eq!(socket, Some(PathBuf::from("/tmp/d.sock")));
            }
            other => panic!("expected Serve, got {other:?}"),
        }
    }

    #[test]
    fn parse_run_shapes() {
        let cli = Cli::try_parse_from(["pled", "run", "do task"]).expect("run basic");
        match cli.command {
            Some(Command::Run {
                prompt,
                json,
                model,
                effort,
                mode,
                dir,
                ..
            }) => {
                assert_eq!(prompt.as_deref(), Some("do task"));
                assert!(!json);
                assert!(model.is_none());
                assert!(effort.is_none());
                assert!(mode.is_none());
                assert!(dir.is_none());
            }
            other => panic!("expected Run, got {other:?}"),
        }

        let cli = Cli::try_parse_from([
            "pled",
            "run",
            "do task",
            "--json",
            "--model",
            "bubna/gemini-3.8-flash",
            "--effort",
            "max",
            "--mode",
            "auto",
            "-C",
            "/var/tmp",
        ])
        .expect("run with all flags");
        match cli.command {
            Some(Command::Run {
                prompt,
                json,
                model,
                effort,
                mode,
                dir,
                ..
            }) => {
                assert_eq!(prompt.as_deref(), Some("do task"));
                assert!(json);
                assert_eq!(model.as_deref(), Some("bubna/gemini-3.8-flash"));
                assert_eq!(effort.as_deref(), Some("max"));
                assert_eq!(mode.as_deref(), Some("auto"));
                assert_eq!(dir, Some(PathBuf::from("/var/tmp")));
            }
            other => panic!("expected Run, got {other:?}"),
        }
    }

    #[test]
    fn parse_sessions_shapes() {
        let cli = Cli::try_parse_from(["pled", "sessions"]).expect("sessions empty");
        match cli.command {
            Some(Command::Sessions { action }) => {
                assert!(action.is_none());
            }
            other => panic!("expected Sessions, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "sessions", "list"]).expect("sessions list");
        match cli.command {
            Some(Command::Sessions {
                action: Some(SessionsAction::List { limit }),
            }) => {
                assert_eq!(limit, 20);
            }
            other => panic!("expected Sessions List, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "sessions", "list", "--limit", "50"])
            .expect("sessions list limit");
        match cli.command {
            Some(Command::Sessions {
                action: Some(SessionsAction::List { limit }),
            }) => {
                assert_eq!(limit, 50);
            }
            other => panic!("expected Sessions List, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "sessions", "delete", "ses_abc123"])
            .expect("sessions delete");
        match cli.command {
            Some(Command::Sessions {
                action: Some(SessionsAction::Delete { id }),
            }) => {
                assert_eq!(id, "ses_abc123");
            }
            other => panic!("expected Sessions Delete, got {other:?}"),
        }
    }

    #[test]
    fn parse_login_shapes() {
        let cli = Cli::try_parse_from(["pled", "login"]).expect("login plain");
        match cli.command {
            Some(Command::Login { provider, list }) => {
                assert!(provider.is_none());
                assert!(!list);
            }
            other => panic!("expected Login empty, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "login", "--list"]).expect("login list");
        match cli.command {
            Some(Command::Login { provider, list }) => {
                assert!(provider.is_none());
                assert!(list);
            }
            other => panic!("expected Login list, got {other:?}"),
        }

        let cli =
            Cli::try_parse_from(["pled", "login", "--provider", "devin"]).expect("login provider");
        match cli.command {
            Some(Command::Login { provider, list }) => {
                assert_eq!(provider.as_deref(), Some("devin"));
                assert!(!list);
            }
            other => panic!("expected Login provider, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "login", "--provider", "devin", "--list"])
            .expect("login provider list");
        match cli.command {
            Some(Command::Login { provider, list }) => {
                assert_eq!(provider.as_deref(), Some("devin"));
                assert!(list);
            }
            other => panic!("expected Login provider list, got {other:?}"),
        }
    }

    #[test]
    fn parse_daemon_shapes() {
        let cli = Cli::try_parse_from(["pled", "daemon", "status"]).expect("daemon status");
        match cli.command {
            Some(Command::Daemon {
                action: DaemonAction::Status,
            }) => {}
            other => panic!("expected Daemon Status, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "daemon", "stop"]).expect("daemon stop");
        match cli.command {
            Some(Command::Daemon {
                action: DaemonAction::Stop { force },
            }) => {
                assert!(!force);
            }
            other => panic!("expected Daemon Stop, got {other:?}"),
        }

        let cli =
            Cli::try_parse_from(["pled", "daemon", "stop", "--force"]).expect("daemon stop force");
        match cli.command {
            Some(Command::Daemon {
                action: DaemonAction::Stop { force },
            }) => {
                assert!(force);
            }
            other => panic!("expected Daemon Stop, got {other:?}"),
        }
    }

    #[test]
    fn parse_remote_connect_shapes() {
        use clap::CommandFactory;
        let cli = Cli::try_parse_from([
            "pled",
            "remote",
            "connect",
            "pled://pair/1/abc",
            "--name",
            "Phone",
            "--listen",
            "5",
        ])
        .expect("remote connect with a code");
        let Some(Command::Remote {
            action:
                RemoteAction::Connect {
                    code,
                    name,
                    identity,
                    listen,
                },
        }) = cli.command
        else {
            panic!("expected remote connect, got {:?}", cli.command);
        };
        assert_eq!(code.as_deref(), Some("pled://pair/1/abc"));
        assert_eq!(name, "Phone");
        assert_eq!(identity, None);
        assert_eq!(listen, 5);

        let cli = Cli::try_parse_from(["pled", "remote", "connect"]).expect("reconnect");
        let Some(Command::Remote {
            action:
                RemoteAction::Connect {
                    code: None,
                    listen: 0,
                    ..
                },
        }) = cli.command
        else {
            panic!("expected a bare remote connect, got {:?}", cli.command);
        };

        // A developer's tool: hidden from `remote --help`, which lists the host commands.
        let help = Cli::command()
            .find_subcommand_mut("remote")
            .expect("remote")
            .render_help()
            .to_string();
        assert!(!help.contains("connect"), "{help}");
        for shown in ["pair", "devices", "revoke"] {
            assert!(help.contains(shown), "{help}");
        }
    }

    #[test]
    fn parse_remote_host_commands() {
        let action = |args: &[&str]| {
            let mut argv = vec!["pled", "remote"];
            argv.extend_from_slice(args);
            match Cli::try_parse_from(argv).expect("parses").command {
                Some(Command::Remote { action }) => action,
                other => panic!("expected remote, got {other:?}"),
            }
        };
        assert_eq!(action(&["pair"]), RemoteAction::Pair);
        assert_eq!(action(&["devices"]), RemoteAction::Devices);
        assert_eq!(
            action(&["revoke", "My phone"]),
            RemoteAction::Revoke {
                device: "My phone".into()
            }
        );
        assert!(Cli::try_parse_from(["pled", "remote", "revoke"]).is_err());
    }

    #[test]
    fn parse_service_actions() {
        for (word, expected) in [
            ("install", ServiceAction::Install),
            ("uninstall", ServiceAction::Uninstall),
            ("status", ServiceAction::Status),
        ] {
            let cli = Cli::try_parse_from(["pled", "service", word]).expect(word);
            match cli.command {
                Some(Command::Service { action }) => assert_eq!(action, expected),
                other => panic!("expected service {word}, got {other:?}"),
            }
        }
        assert!(Cli::try_parse_from(["pled", "service"]).is_err());
    }

    #[test]
    #[cfg(feature = "acp")]
    fn parse_acp_shape() {
        let cli = Cli::try_parse_from(["pled", "acp"]).expect("acp plain");
        match cli.command {
            Some(Command::Acp) => {}
            other => panic!("expected Acp, got {other:?}"),
        }
    }

    #[test]
    fn parse_sandbox_bridge_keeps_command_flags() {
        let cli = Cli::try_parse_from([
            "pled",
            "sandbox-bridge",
            "--socket",
            "/s/p.sock",
            "--port",
            "3128",
            "--",
            "sh",
            "-c",
            "echo hi",
        ])
        .expect("sandbox-bridge");
        match cli.command {
            Some(Command::SandboxBridge {
                socket,
                port,
                command,
            }) => {
                assert_eq!(socket, PathBuf::from("/s/p.sock"));
                assert_eq!(port, 3128);
                assert_eq!(command, ["sh", "-c", "echo hi"]);
            }
            other => panic!("expected SandboxBridge, got {other:?}"),
        }
        assert!(
            Cli::try_parse_from(["pled", "sandbox-bridge", "--socket", "/s", "--port", "1"])
                .is_err()
        );
    }

    #[test]
    fn parse_invalid_flag() {
        assert!(Cli::try_parse_from(["pled", "--unknown-flag"]).is_err());
    }

    #[test]
    fn build_attach_resume() {
        let cwd = PathBuf::from("/workspace");
        let attach = build_attach(
            Some("pled-99990000-1111".to_string()),
            false,
            cwd.clone(),
            Some(ModelRoute::new("p", "m")),
            Some(Effort::High),
            Some(Mode::Auto),
        );
        assert_eq!(
            attach,
            Attach::Resume {
                session: SessionId::new("pled-99990000-1111"),
            }
        );
    }

    #[test]
    fn build_attach_new() {
        let cwd = PathBuf::from("/workspace");
        let route = ModelRoute::new("bubna", "gemini-3.8-flash");
        let attach = build_attach(
            None,
            false,
            cwd.clone(),
            Some(route.clone()),
            Some(Effort::Max),
            Some(Mode::Bypass),
        );
        assert_eq!(
            attach,
            Attach::New {
                cwd: cwd.clone(),
                model: Some(route),
                effort: Some(Effort::Max),
                mode: Some(Mode::Bypass),
            }
        );
    }

    #[test]
    fn build_attach_empty_resume_falls_back_to_new() {
        let cwd = PathBuf::from("/workspace");
        let attach = build_attach(
            Some("   ".to_string()),
            false,
            cwd.clone(),
            None,
            None,
            None,
        );
        assert_eq!(
            attach,
            Attach::New {
                cwd,
                model: None,
                effort: None,
                mode: None,
            }
        );
    }

    #[test]
    fn parse_overrides() {
        let config = pled_harness_types::Config::default();

        assert!(parse_model_override(None, &config).unwrap().is_none());
        let route = parse_model_override(Some("bubna/gemini"), &config)
            .unwrap()
            .unwrap();
        assert_eq!(route.provider, "bubna");
        assert_eq!(route.model, "gemini");

        let mut restricted = pled_harness_types::Config::default();
        restricted.provider.allowed_models = vec!["devin/swe-2-1".into()];
        assert_eq!(
            parse_model_override(Some("devin/swe-2-1"), &restricted)
                .unwrap()
                .unwrap(),
            pled_harness_types::ModelRoute::new("devin", "swe-2-1")
        );
        let err = parse_model_override(Some("opencode/big-pickle"), &restricted)
            .unwrap_err()
            .to_string();
        assert!(err.contains("allowed_models"), "{err}");
        assert!(err.contains("devin/swe-2-1"), "{err}");

        // An external-cli provider has no config entry and no AuthStore record, yet
        // its prefix must win over the default provider.
        let mut qwen_default = pled_harness_types::Config::default();
        qwen_default
            .providers
            .insert("qwen".into(), pled_harness_types::ProviderConfig::default());
        assert_eq!(
            parse_model_override(Some("antigravity/claude-opus-5-5"), &qwen_default)
                .unwrap()
                .unwrap(),
            pled_harness_types::ModelRoute::new("antigravity", "claude-opus-5-5")
        );

        assert!(parse_effort_override(None).unwrap().is_none());
        assert_eq!(
            parse_effort_override(Some("high")).unwrap(),
            Some(Effort::High)
        );
        assert_eq!(
            parse_effort_override(Some("max")).unwrap(),
            Some(Effort::Max)
        );
        assert!(parse_effort_override(Some("invalid")).is_err());

        assert!(parse_mode_override(None).unwrap().is_none());
        assert_eq!(
            parse_mode_override(Some("bypass")).unwrap(),
            Some(Mode::Bypass)
        );
        assert_eq!(parse_mode_override(Some("auto")).unwrap(), Some(Mode::Auto));
        assert!(parse_mode_override(Some("invalid")).is_err());
    }

    #[test]
    fn parse_continue_flags() {
        let cli = Cli::try_parse_from(["pled", "-c"]).expect("-c");
        assert!(cli.continue_latest);
        let cli = Cli::try_parse_from(["pled", "--continue", "go on"]).expect("--continue");
        assert!(cli.continue_latest);
        assert_eq!(cli.prompt.as_deref(), Some("go on"));
        assert!(Cli::try_parse_from(["pled", "-c", "-s", "ses_a"]).is_err());

        let cli = Cli::try_parse_from(["pled", "run", "-s", "ses_a", "next"]).expect("run -s");
        match cli.command {
            Some(Command::Run {
                prompt,
                session,
                continue_latest,
                ..
            }) => {
                assert_eq!(prompt.as_deref(), Some("next"));
                assert_eq!(session.as_deref(), Some("ses_a"));
                assert!(!continue_latest);
            }
            other => panic!("expected Run, got {other:?}"),
        }
        let cli = Cli::try_parse_from(["pled", "run", "-c"]).expect("run -c, prompt on stdin");
        match cli.command {
            Some(Command::Run {
                prompt,
                continue_latest,
                ..
            }) => {
                assert!(prompt.is_none());
                assert!(continue_latest);
            }
            other => panic!("expected Run, got {other:?}"),
        }
        let cli = Cli::try_parse_from(["pled", "run", "-"]).expect("run -");
        assert!(matches!(cli.command, Some(Command::Run { prompt: Some(p), .. }) if p == "-"));
        assert!(Cli::try_parse_from(["pled", "run", "-c", "-s", "ses_a", "x"]).is_err());
    }

    #[test]
    fn build_attach_continue_is_latest_and_session_wins() {
        let cwd = PathBuf::from("/workspace");
        let attach = build_attach(None, true, cwd.clone(), None, Some(Effort::High), None);
        assert_eq!(attach, Attach::Latest { cwd: cwd.clone() });
        let attach = build_attach(Some("ses_a".to_string()), true, cwd, None, None, None);
        assert_eq!(
            attach,
            Attach::Resume {
                session: SessionId::new("ses_a"),
            }
        );
    }

    #[test]
    fn override_requests_only_for_existing_sessions() {
        let route = ModelRoute::new("p", "m");
        let new = build_attach(
            None,
            false,
            PathBuf::from("/w"),
            Some(route.clone()),
            None,
            None,
        );
        assert!(override_requests(&new, Some(route.clone()), Some(Effort::Low), None).is_empty());

        let latest = Attach::Latest {
            cwd: PathBuf::from("/w"),
        };
        assert_eq!(
            override_requests(&latest, Some(route.clone()), None, Some(Mode::Plan)),
            vec![
                Request::SetModel(route),
                Request::SetMode { mode: Mode::Plan }
            ]
        );
        let resume = Attach::Resume {
            session: SessionId::new("ses_a"),
        };
        assert!(override_requests(&resume, None, None, None).is_empty());
    }

    #[test]
    fn resolve_prompt_sources() {
        let none: &[u8] = b"";
        assert_eq!(
            resolve_prompt(Some("arg".to_string()), none, false).unwrap(),
            "arg"
        );
        assert_eq!(
            resolve_prompt(Some("-".to_string()), &b"piped\n"[..], false).unwrap(),
            "piped\n"
        );
        assert_eq!(resolve_prompt(None, &b"piped"[..], false).unwrap(), "piped");
        // A terminal on stdin with no argument: nothing to read, fail fast.
        assert!(resolve_prompt(None, none, true).is_err());
        // An explicit `-` reads even a terminal.
        assert_eq!(
            resolve_prompt(Some("-".to_string()), &b"typed"[..], true).unwrap(),
            "typed"
        );
        assert!(resolve_prompt(None, &b"  \n"[..], false).is_err());
        assert!(resolve_prompt(None, &[0xff, 0xfe][..], false).is_err());
        let huge = vec![b'a'; PROMPT_MAX_BYTES + 1];
        assert!(resolve_prompt(None, &huge[..], false).is_err());
        let max = vec![b'a'; PROMPT_MAX_BYTES];
        assert_eq!(
            resolve_prompt(None, &max[..], false).unwrap().len(),
            PROMPT_MAX_BYTES
        );
    }

    #[test]
    fn parse_tui_shapes() {
        let cli = Cli::try_parse_from(["pled", "tui"]).expect("tui plain");
        match cli.command {
            Some(Command::Tui {
                prompt,
                session,
                continue_latest,
                model,
                effort,
                mode,
                dir,
                socket,
                analyze_mode,
                remote,
            }) => {
                assert!(prompt.is_none());
                assert!(session.is_none());
                assert!(!continue_latest);
                assert!(model.is_none());
                assert!(effort.is_none());
                assert!(mode.is_none());
                assert!(dir.is_none());
                assert!(socket.is_none());
                assert!(!analyze_mode);
                assert!(remote.is_none());
            }
            other => panic!("expected Tui, got {other:?}"),
        }

        let cli = Cli::try_parse_from([
            "pled",
            "tui",
            "fix it",
            "-s",
            "ses-123",
            "--model",
            "bubna/gemini-3.8-flash",
            "--effort",
            "high",
            "--mode",
            "plan",
            "-C",
            "/tmp",
            "--socket",
            "/tmp/p.sock",
            "--analyze-mode",
        ])
        .expect("tui with flags");
        match cli.command {
            Some(Command::Tui {
                prompt,
                session,
                continue_latest,
                model,
                effort,
                mode,
                dir,
                socket,
                analyze_mode,
                remote,
            }) => {
                assert_eq!(prompt.as_deref(), Some("fix it"));
                assert_eq!(session.as_deref(), Some("ses-123"));
                assert!(!continue_latest);
                assert_eq!(model.as_deref(), Some("bubna/gemini-3.8-flash"));
                assert_eq!(effort.as_deref(), Some("high"));
                assert_eq!(mode.as_deref(), Some("plan"));
                assert_eq!(dir, Some(PathBuf::from("/tmp")));
                assert_eq!(socket, Some(PathBuf::from("/tmp/p.sock")));
                assert!(analyze_mode);
                assert!(remote.is_none());
            }
            other => panic!("expected Tui with flags, got {other:?}"),
        }

        let cli = Cli::try_parse_from(["pled", "tui", "-c"]).expect("tui -c");
        assert!(matches!(
            cli.command,
            Some(Command::Tui {
                continue_latest: true,
                ..
            })
        ));
        assert!(Cli::try_parse_from(["pled", "tui", "-c", "-s", "ses-1"]).is_err());
    }

    #[test]
    fn has_display_env_detects_wayland_or_x11() {
        use std::ffi::OsStr;

        assert!(!has_display_env(None, None));
        assert!(!has_display_env(Some(OsStr::new("")), Some(OsStr::new(""))));
        assert!(has_display_env(Some(OsStr::new("wayland-0")), None));
        assert!(has_display_env(None, Some(OsStr::new(":0"))));
        assert!(has_display_env(
            Some(OsStr::new("wayland-0")),
            Some(OsStr::new(":0"))
        ));
    }

    /// `pled 1.1.0 (8e7dc6b)`; the bare semver when built without git.
    #[test]
    fn version_names_the_build() {
        let shown = <Cli as clap::CommandFactory>::command().render_version();
        let semver = env!("CARGO_PKG_VERSION");
        assert_eq!(
            shown.trim(),
            format!("pled {}", pled_harness_config::DISPLAY_VERSION)
        );
        match pled_harness_config::APP_VERSION.split_once('+') {
            Some((version, build)) => {
                assert_eq!(version, semver);
                assert_eq!(
                    pled_harness_config::DISPLAY_VERSION,
                    format!("{semver} ({build})")
                );
            }
            None => assert_eq!(pled_harness_config::DISPLAY_VERSION, semver),
        }
    }

    #[test]
    fn update_parses_check_and_variant() {
        use crate::cli::UpdateVariant;
        let cli = Cli::try_parse_from(["pled", "update", "--check", "--variant", "musl"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Update {
                check: true,
                variant: Some(UpdateVariant::Musl)
            })
        ));
        let bare = Cli::try_parse_from(["pled", "update"]).unwrap();
        assert!(matches!(
            bare.command,
            Some(Command::Update {
                check: false,
                variant: None
            })
        ));
        assert!(Cli::try_parse_from(["pled", "update", "--variant", "v9"]).is_err());
    }
}
