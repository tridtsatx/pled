#![cfg(windows)]

use pled_harness_installer::{InstallerError, job};
use pled_harness_update::{http_client, variant::variant_for};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

// The test runtime owns the listener, including on assertion failure.
async fn listings() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut lines = BufReader::new((&mut socket).take(8192)).lines();
            let Some(request) = lines.next_line().await.unwrap() else {
                continue;
            };
            while let Some(line) = lines.next_line().await.unwrap() {
                if line.is_empty() {
                    break;
                }
            }
            let body = match request.split_ascii_whitespace().nth(1) {
                Some("/downloads.json") => {
                    r#"{"files":[
                    {"name":"pled-harness-2.0.0-x86_64-windows-v2.exe"},
                    {"name":"pled-harness-1.10.0-x86_64-windows-v3.exe"},
                    {"name":"pled-harness-1.9.0-x86_64-windows-v3.exe"},
                    {"name":"pled-harness-9.0.0-x86_64-windows-setup.exe"}
                ]}"#
                }
                Some("/baseline/downloads.json") => {
                    r#"{"files":[
                    {"name":"pled-harness-3.0.0-x86_64-linux-v3"},
                    {"name":"pled-harness-1.8.0-x86_64-windows-v2.exe"}
                ]}"#
                }
                Some("/avx/downloads.json") => {
                    r#"{"files":[{"name":"pled-harness-1.10.0-x86_64-windows-v3.exe"}]}"#
                }
                _ => panic!("unexpected installer request: {request}"),
            };
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
    });
    base
}

#[test]
fn setup_offers_the_cpu_build_and_only_falls_back_to_baseline() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let base = listings().await;
        let client = http_client(Some("none")).unwrap();
        // A release can be moving either way between machines; the CPU wins over its label.
        let avx = variant_for("windows-v2", true, true);
        let baseline = variant_for("windows-v3", true, false);
        let offered = job::offer(&client, &base, avx).await.unwrap();
        assert_eq!(offered.name, "pled-harness-1.10.0-x86_64-windows-v3.exe");
        let offered = job::offer(&client, &base, baseline).await.unwrap();
        assert_eq!(offered.name, "pled-harness-2.0.0-x86_64-windows-v2.exe");

        let fallback = job::offer(&client, &format!("{base}/baseline"), avx)
            .await
            .unwrap();
        assert_eq!(fallback.name, "pled-harness-1.8.0-x86_64-windows-v2.exe");
        assert_eq!(fallback.variant, "windows-v2");
        assert!(matches!(
            job::offer(&client, &format!("{base}/avx"), baseline).await,
            Err(InstallerError::NoBuild { variant, .. }) if variant == "windows-v2"
        ));
    });
}
