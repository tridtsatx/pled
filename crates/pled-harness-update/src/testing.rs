//! A local HTTP/1.1 server and fixtures for the tests: no network, no mocks of our own
//! code, only a real client talking to a real socket.

use std::collections::HashMap;
#[cfg(unix)]
use std::path::Path;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Serves `routes` (path to body) and 404s the rest. Each request is counted per path.
pub(crate) struct Server {
    pub base: String,
    pub hits: Arc<Mutex<HashMap<String, usize>>>,
    /// The `User-Agent` of every request, in arrival order.
    pub agents: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub(crate) async fn start(routes: HashMap<String, Vec<u8>>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let hits: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
        let counted = Arc::clone(&hits);
        let agents: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen_agents = Arc::clone(&agents);
        let routes = Arc::new(routes);
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let routes = Arc::clone(&routes);
                let counted = Arc::clone(&counted);
                let seen_agents = Arc::clone(&seen_agents);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let agent = head
                        .lines()
                        .find_map(|l| {
                            let (name, value) = l.split_once(':')?;
                            name.eq_ignore_ascii_case("user-agent")
                                .then(|| value.trim().to_string())
                        })
                        .unwrap_or_default();
                    seen_agents.lock().expect("agents").push(agent);
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    *counted
                        .lock()
                        .expect("hits")
                        .entry(path.clone())
                        .or_default() += 1;
                    let (status, body) = match routes.get(&path) {
                        Some(body) => ("200 OK", body.as_slice()),
                        None => ("404 Not Found", b"not found".as_slice()),
                    };
                    let reply = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(reply.as_bytes()).await;
                    let _ = socket.write_all(body).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        Server { base, hits, agents }
    }

    pub(crate) fn hits(&self, path: &str) -> usize {
        self.hits
            .lock()
            .expect("hits")
            .get(path)
            .copied()
            .unwrap_or(0)
    }
}

pub(crate) fn client() -> reqwest::Client {
    // No proxy: the sandbox's environment must not capture 127.0.0.1.
    pled_harness_net::client_builder(&pled_harness_net::ProxySetting::Disabled)
        .expect("builder")
        .build()
        .expect("client")
}

#[cfg(unix)]
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(unix)]
/// A "binary": a shell script that answers `--version` like pled does.
pub(crate) fn fake_binary(version: &str) -> Vec<u8> {
    format!("#!/bin/sh\necho 'pled {version} (abc1234)'\n").into_bytes()
}

#[cfg(unix)]
/// Puts a script that is the "installed" pled at `dir/pled` and returns its path.
pub(crate) fn installed_exe(dir: &Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let exe = dir.join("pled");
    std::fs::write(&exe, fake_binary("1.0.0")).expect("write exe");
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    exe
}

#[cfg(unix)]
/// Root ignores directory modes, so a read-only dir does not stop it.
pub(crate) fn is_root() -> bool {
    std::fs::read_to_string("/proc/self/status").is_ok_and(|status| {
        status
            .lines()
            .any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(2) == Some("0"))
    })
}
