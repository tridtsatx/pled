//! `pled-installer.exe` (published as `pled-harness-<version>-x86_64-windows-setup.exe`): the
//! Pled Setup window. `--uninstall` opens the uninstaller instead; `--silent` does either
//! without a window, with the defaults; `--help` prints the usage. Environment, as
//! `install.ps1`: `PLED_INSTALL_BASE` (the release server), `PLED_INSTALL_DIR` (the folder).

// A window program: no console of its own. Its output reaches a console only when the caller
// redirects it (`pled-installer.exe --help | more`, a script); without one std drops it.
#![windows_subsystem = "windows"]

use pled_harness_i18n::t;
use pled_harness_installer::plan::parse_args;

fn main() {
    pled_harness_i18n::set_language(pled_harness_i18n::AUTO);
    let mut argv = std::env::args();
    let program = argv
        .next()
        .and_then(|path| {
            std::path::Path::new(&path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "pled-installer.exe".to_owned());
    let args = parse_args(&argv.collect::<Vec<_>>());
    if args.help {
        println!("{}", t!("installer-help", program = program));
        return;
    }
    run(args);
}

#[cfg(windows)]
fn run(args: pled_harness_installer::plan::Args) {
    use pled_harness_installer::job;
    use pled_harness_installer::plan::Mode;
    use pled_harness_installer::ui::{self, Setup};

    // One worker: a download and a `pled.exe` run, one at a time.
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!(
                "pled-installer: {}",
                t!("installer-error-task", error = error.to_string())
            );
            std::process::exit(1);
        }
    };
    if args.silent {
        // Without a window the outcome is the exit code (and the output, when redirected).
        let outcome = runtime.block_on(async {
            match args.mode {
                Mode::Install => job::install_silently().await.map(|exe| {
                    t!(
                        "installer-silent-installed",
                        path = exe.display().to_string()
                    )
                }),
                Mode::Uninstall => job::uninstall_silently()
                    .await
                    .map(|()| t!("installer-done-uninstall")),
            }
        });
        match outcome {
            Ok(done) => println!("{done}"),
            Err(error) => {
                eprintln!("pled-installer: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    let setup = Setup {
        mode: args.mode,
        runtime: runtime.handle().clone(),
    };
    gpui_platform::application().run(move |cx| ui::open(setup, cx));
    runtime.shutdown_background();
}

#[cfg(not(windows))]
fn run(_args: pled_harness_installer::plan::Args) {
    eprintln!("{}", t!("installer-error-unsupported"));
    std::process::exit(2);
}
