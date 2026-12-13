//! Shared fixture of the tests: a temp tree with a home, a project and an
//! outsider, all canonical.

use std::collections::BTreeMap;
use std::path::PathBuf;

use pled_harness_types::SandboxConfig;

use crate::consent::ConsentStore;
use crate::resolve::{HostOs, ResolveEnv, ResolveRequest, Resolved, resolve_policy};
use crate::tmp::create_private_tmp;

pub(crate) struct Fixture {
    _guard: tempfile::TempDir,
    pub base: PathBuf,
    pub home: PathBuf,
    pub proj: PathBuf,
    pub outside: PathBuf,
    pub tmp: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        Self::new_in(&std::env::temp_dir())
    }

    /// The tree under `parent` (a directory that exists) instead of the system temp dir.
    pub fn new_in(parent: &std::path::Path) -> Self {
        let guard = tempfile::tempdir_in(parent).unwrap();
        let base = std::fs::canonicalize(guard.path()).unwrap();
        let home = base.join("home");
        let proj = base.join("proj");
        let outside = base.join("outside");
        let tmp = base.join("sandbox-tmp/s1");
        for dir in [
            home.join(".ssh"),
            home.join(".cargo/registry"),
            home.join("work"),
            proj.join(".pled"),
            proj.join(".git/hooks"),
            outside.clone(),
        ] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(home.join(".ssh/id_rsa"), "KEY").unwrap();
        std::fs::write(outside.join("data.txt"), "data").unwrap();
        create_private_tmp(&tmp).unwrap();
        Self {
            _guard: guard,
            base,
            home,
            proj,
            outside,
            tmp,
        }
    }

    pub fn env(&self) -> ResolveEnv {
        ResolveEnv {
            home: self.home.clone(),
            vars: BTreeMap::from([("HOME".to_owned(), self.home.display().to_string())]),
            os: if cfg!(windows) {
                HostOs::Windows
            } else {
                HostOs::Linux
            },
            own_secret_files: Vec::new(),
            own_protected_files: Vec::new(),
            own_read_dirs: Vec::new(),
        }
    }

    pub fn write_project_file(&self, text: &str) {
        std::fs::write(self.proj.join(".pled/sandbox.toml"), text).unwrap();
    }

    pub fn resolve(&self, config: &SandboxConfig) -> Resolved {
        self.resolve_with(config, &ConsentStore::default(), &self.env())
    }

    pub fn resolve_with(
        &self,
        config: &SandboxConfig,
        consent: &ConsentStore,
        env: &ResolveEnv,
    ) -> Resolved {
        resolve_policy(&ResolveRequest {
            config,
            project_root: &self.proj,
            consent,
            env,
            tmp_dir: &self.tmp,
        })
        .unwrap()
    }
}

pub(crate) fn config(mode: &str) -> SandboxConfig {
    SandboxConfig {
        mode: pled_harness_types::SandboxMode::parse(mode).unwrap(),
        ..SandboxConfig::default()
    }
}
