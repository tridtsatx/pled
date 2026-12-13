//! A temp tree with a home, a project and an outsider, and a sandbox policy
//! resolved over it, for the tool tests.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use pled_harness_sandbox::{
    ConsentStore, HostOs, ResolveEnv, ResolveRequest, SandboxConfig, SandboxMode, SandboxPolicy,
    create_private_tmp, resolve_policy,
};

use crate::ToolCtx;
use crate::test_support::{StubToolHost, stub_ctx};

pub(crate) struct Fixture {
    _guard: tempfile::TempDir,
    pub home: PathBuf,
    pub proj: PathBuf,
    pub outside: PathBuf,
    tmp: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        let guard = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(guard.path()).unwrap();
        let (home, proj, outside) = (base.join("home"), base.join("proj"), base.join("outside"));
        let tmp = base.join("sandbox-tmp/s1");
        for dir in [
            home.join(".ssh"),
            proj.join(".git/hooks"),
            proj.join("src"),
            proj.join("private"),
            outside.clone(),
        ] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(home.join(".ssh/id_rsa"), "KEY").unwrap();
        std::fs::write(outside.join("data.txt"), "needle outside").unwrap();
        std::fs::write(proj.join("pub.txt"), "needle public").unwrap();
        std::fs::write(proj.join("private/x.txt"), "needle private").unwrap();
        std::fs::write(proj.join("src/lib.rs"), "pub fn open() {}\n").unwrap();
        std::fs::write(proj.join(".git/config"), "[core]\n").unwrap();
        create_private_tmp(&tmp).unwrap();
        Self {
            _guard: guard,
            home,
            proj,
            outside,
            tmp,
        }
    }

    /// The policy of `mode` (`off`, `default`, `strict`) with `<proj>/private`
    /// added to `deny_read`.
    pub fn policy(&self, mode: &str) -> Arc<SandboxPolicy> {
        let config = SandboxConfig {
            mode: SandboxMode::parse(mode).unwrap(),
            deny_read: vec![self.proj.join("private").display().to_string()],
            ..SandboxConfig::default()
        };
        let env = ResolveEnv {
            home: self.home.clone(),
            vars: BTreeMap::new(),
            os: if cfg!(windows) {
                HostOs::Windows
            } else {
                HostOs::Linux
            },
            own_secret_files: Vec::new(),
            own_protected_files: Vec::new(),
            own_read_dirs: Vec::new(),
        };
        let resolved = resolve_policy(&ResolveRequest {
            config: &config,
            project_root: &self.proj,
            consent: &ConsentStore::default(),
            env: &env,
            tmp_dir: &self.tmp,
        })
        .unwrap();
        Arc::new(resolved.policy)
    }

    /// A call context in the project whose host enforces the policy of `mode`.
    pub fn ctx(&self, mode: &str) -> (ToolCtx, Arc<StubToolHost>) {
        let host = Arc::new(StubToolHost {
            policy: Some(self.policy(mode)),
            ..StubToolHost::default()
        });
        let mut ctx = stub_ctx(host.clone());
        ctx.cwd = self.proj.clone();
        (ctx, host)
    }
}
