//! The window's state and what its buttons do. The work runs on the installer's Tokio runtime
//! (`crate::job`); its progress comes back through a channel that the window awaits, so
//! nothing polls and nothing runs at rest.

use std::path::PathBuf;

use gpui::{Context, PathPromptOptions, SharedString, Task, Window};
use pled_harness_i18n::t;
use pled_harness_update::{Progress, Release};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::InstallerError;
use crate::job::{self, Step};
use crate::plan::{self, Mode, Plan};
use crate::system;

/// What `main` hands the window.
pub struct Setup {
    pub mode: Mode,
    /// The runtime the downloads and system changes run on.
    pub runtime: Handle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// Reading the release listing.
    Loading,
    /// Waiting for the button.
    Ready,
    Busy(Busy),
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Busy {
    Download { done: u64, total: Option<u64> },
    Verify,
    Place,
    Integrate,
    Remove,
}

pub struct SetupView {
    pub(super) mode: Mode,
    runtime: Handle,
    /// The release server, or why it is unusable.
    base: Result<String, String>,
    client: Result<reqwest::Client, String>,
    pub(super) variant: &'static str,
    pub(super) release: Option<Release>,
    pub(super) dir: Option<PathBuf>,
    pub(super) shortcut: bool,
    pub(super) path: bool,
    pub(super) links: bool,
    /// Uninstall: also delete [`Self::data_dirs`] (`pled.exe` does, with `--purge`).
    pub(super) purge: bool,
    pub(super) data_dirs: Vec<PathBuf>,
    pub(super) stage: Stage,
    pub(super) error: Option<SharedString>,
    /// The installed `pled.exe`, once done.
    exe: Option<PathBuf>,
    /// The job under way; dropping it drops its result.
    task: Option<Task<()>>,
}

impl SetupView {
    pub fn new(setup: Setup, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let base = plan::base_from(std::env::var("PLED_INSTALL_BASE").ok().as_deref())
            .map_err(|err| err.to_string());
        let client = pled_harness_update::http_client(None)
            .map_err(|err| InstallerError::Client(err).to_string());
        // A reinstall goes where the last install went.
        let dir = job::target_dir();
        let mut view = Self {
            mode: setup.mode,
            runtime: setup.runtime,
            base,
            client,
            variant: pled_harness_update::windows_variant(),
            release: None,
            error: dir
                .is_none()
                .then(|| InstallerError::NoHome.to_string().into()),
            dir,
            shortcut: true,
            path: true,
            links: true,
            purge: false,
            data_dirs: plan::data_dirs_here(),
            stage: Stage::Ready,
            exe: None,
            task: None,
        };
        if view.mode == Mode::Install {
            view.load(cx);
        }
        view
    }

    pub(super) fn base(&self) -> &str {
        self.base.as_deref().unwrap_or(plan::DEFAULT_BASE)
    }

    fn ready(&self) -> Result<(reqwest::Client, String), String> {
        let client = self.client.clone()?;
        let base = self.base.clone()?;
        Ok((client, base))
    }

    fn fail(&mut self, error: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.stage = Stage::Ready;
        self.error = Some(error.into());
        self.task = None;
        cx.notify();
    }

    /// Reads the listing for the version to offer.
    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        let (client, base) = match self.ready() {
            Ok(ready) => ready,
            Err(error) => return self.fail(error, cx),
        };
        self.stage = Stage::Loading;
        self.error = None;
        let variant = self.variant;
        let job = self
            .runtime
            .spawn(async move { job::offer(&client, &base, variant).await });
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = job
                .await
                .unwrap_or_else(|err| Err(InstallerError::Task(err.to_string())));
            let _ = this.update(cx, |this, cx| match result {
                Ok(release) => {
                    this.release = Some(release);
                    this.stage = Stage::Ready;
                    this.task = None;
                    cx.notify();
                }
                Err(error) => this.fail(error.to_string(), cx),
            });
        }));
        cx.notify();
    }

    pub(super) fn install(&mut self, cx: &mut Context<Self>) {
        let (client, base) = match self.ready() {
            Ok(ready) => ready,
            Err(error) => return self.fail(error, cx),
        };
        let (Some(release), Some(dir)) = (self.release.clone(), self.dir.clone()) else {
            return self.load(cx);
        };
        let plan = Plan {
            base,
            dir,
            shortcut: self.shortcut,
            path: self.path,
            links: self.links,
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        // One message per thousandth of the download (or per MiB when the size is unknown),
        // not per received chunk.
        let mut last = None;
        let report = move |step: Step| {
            let mark = match step {
                Step::Fetch(Progress::Download { done, total }) => {
                    Some(job::permille(done, total).map_or(done >> 20, u64::from))
                }
                Step::Fetch(Progress::Verify | Progress::Place) | Step::Integrate => None,
            };
            if mark.is_none() || mark != last {
                last = mark;
                let _ = tx.send(step);
            }
        };
        let job = self
            .runtime
            .spawn(async move { job::install(&client, plan, release, report).await });
        self.stage = Stage::Busy(Busy::Download {
            done: 0,
            total: None,
        });
        self.error = None;
        cx.notify();
        self.task = Some(cx.spawn(async move |this, cx| {
            while let Some(step) = rx.recv().await {
                let _ = this.update(cx, |this, cx| this.show(step, cx));
            }
            let result = job
                .await
                .unwrap_or_else(|err| Err(InstallerError::Task(err.to_string())));
            let _ = this.update(cx, |this, cx| match result {
                Ok(exe) => this.finish(Some(exe), cx),
                Err(error) => this.fail(error.to_string(), cx),
            });
        }));
    }

    pub(super) fn uninstall(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.dir.clone() else {
            return self.fail(InstallerError::NoHome.to_string(), cx);
        };
        let job = self.runtime.spawn(job::uninstall(dir, self.purge));
        self.stage = Stage::Busy(Busy::Remove);
        self.error = None;
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = job
                .await
                .unwrap_or_else(|err| Err(InstallerError::Task(err.to_string())));
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => this.finish(None, cx),
                Err(error) => this.fail(error.to_string(), cx),
            });
        }));
        cx.notify();
    }

    /// Retries what failed: the listing when there is no version yet, else the job.
    pub(super) fn retry(&mut self, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Install if self.release.is_none() => self.load(cx),
            Mode::Install => self.install(cx),
            Mode::Uninstall => self.uninstall(cx),
        }
    }

    pub(super) fn launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(exe) = self.exe.clone() else {
            return;
        };
        match system::launch(&exe) {
            Ok(()) => window.remove_window(),
            Err(error) => {
                self.error = Some(error.to_string().into());
                cx.notify();
            }
        }
    }

    /// Lets the user pick another install folder.
    pub(super) fn choose_dir(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("installer-dir-pick").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    this.dir = Some(dir);
                    this.error = None;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn busy(&self) -> bool {
        matches!(self.stage, Stage::Loading | Stage::Busy(_))
    }

    fn show(&mut self, step: Step, cx: &mut Context<Self>) {
        self.stage = Stage::Busy(match step {
            Step::Fetch(Progress::Download { done, total }) => Busy::Download { done, total },
            Step::Fetch(Progress::Verify) => Busy::Verify,
            Step::Fetch(Progress::Place) => Busy::Place,
            Step::Integrate => Busy::Integrate,
        });
        cx.notify();
    }

    fn finish(&mut self, exe: Option<PathBuf>, cx: &mut Context<Self>) {
        self.stage = Stage::Done;
        self.exe = exe;
        self.task = None;
        cx.notify();
    }
}
