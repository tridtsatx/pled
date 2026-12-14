use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

fn endpoint(dir: &Path) -> Endpoint {
    Endpoint::new(dir.join("daemon.sock"))
}

#[tokio::test]
async fn messages_round_trip_over_successive_connections() {
    let dir = tempfile::tempdir().expect("tempdir");
    let endpoint = endpoint(dir.path());
    let listener = bind(&endpoint).expect("bind");

    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let mut stream = listener.accept().await.expect("accept");
            let mut buf = [0u8; 5];
            stream.read_exact(&mut buf).await.expect("read");
            stream.write_all(&buf).await.expect("write");
        }
    });

    for message in [b"first", b"again"] {
        let mut stream = connect(&endpoint).await.expect("connect");
        stream.write_all(message).await.expect("write");
        let mut echo = [0u8; 5];
        stream.read_exact(&mut echo).await.expect("read");
        assert_eq!(&echo, message);
    }
    server.await.expect("server");
}

#[tokio::test]
async fn split_halves_carry_both_directions_and_the_drop_ends_the_peer() {
    let dir = tempfile::tempdir().expect("tempdir");
    let endpoint = endpoint(dir.path());
    let listener = bind(&endpoint).expect("bind");
    let client = connect(&endpoint).await.expect("connect");
    let accepted = listener.accept().await.expect("accept");

    let (mut read, mut write) = accepted.into_split();
    let (mut client_read, mut client_write) = client.into_split();
    write.write_all(b"ping").await.expect("write");
    let mut buf = [0u8; 4];
    client_read.read_exact(&mut buf).await.expect("read");
    assert_eq!(&buf, b"ping");
    client_write.write_all(b"pong").await.expect("write");
    read.read_exact(&mut buf).await.expect("read");
    assert_eq!(&buf, b"pong");

    // Written right before the drop, still delivered; then EOF.
    write.write_all(b"last").await.expect("write");
    drop((read, write));
    let mut rest = Vec::new();
    client_read
        .read_to_end(&mut rest)
        .await
        .expect("read to EOF");
    assert_eq!(rest, b"last");
}

#[tokio::test]
async fn peer_pid_is_the_other_process() {
    let dir = tempfile::tempdir().expect("tempdir");
    let endpoint = endpoint(dir.path());
    let listener = bind(&endpoint).expect("bind");
    let client = connect(&endpoint).await.expect("connect");
    let accepted = listener.accept().await.expect("accept");

    if cfg!(any(target_os = "linux", windows)) {
        assert_eq!(accepted.peer_pid(), Some(std::process::id()));
        assert_eq!(client.peer_pid(), Some(std::process::id()));
    }
}

#[tokio::test]
async fn a_live_listener_keeps_its_endpoint() {
    let dir = tempfile::tempdir().expect("tempdir");
    let endpoint = endpoint(dir.path());
    let _listener = bind(&endpoint).expect("bind");

    let error = bind(&endpoint).expect_err("second bind");
    assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
}

#[tokio::test]
async fn nobody_listening_fails_the_connect() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(connect(&endpoint(dir.path())).await.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn a_stale_socket_is_replaced_by_a_private_one() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().expect("tempdir");
    let endpoint = endpoint(dir.path());
    drop(bind(&endpoint).expect("first bind"));
    assert!(
        endpoint.path().exists(),
        "a dropped listener leaves its file"
    );

    let listener = bind(&endpoint).expect("bind over the stale file");
    let mode = std::fs::metadata(endpoint.path())
        .expect("socket metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let _client = connect(&endpoint).await.expect("connect");
    listener.accept().await.expect("accept");
}

/// Unix keeps tokio's half-close: the peer reads EOF while this side still reads.
#[cfg(unix)]
#[tokio::test]
async fn shutdown_half_closes_on_unix() {
    let dir = tempfile::tempdir().expect("tempdir");
    let endpoint = endpoint(dir.path());
    let listener = bind(&endpoint).expect("bind");
    let client = connect(&endpoint).await.expect("connect");
    let mut accepted = listener.accept().await.expect("accept");

    let (mut client_read, mut client_write) = client.into_split();
    client_write.shutdown().await.expect("shutdown");
    let mut buf = Vec::new();
    accepted.read_to_end(&mut buf).await.expect("EOF");
    accepted.write_all(b"after").await.expect("write");
    let mut reply = [0u8; 5];
    client_read.read_exact(&mut reply).await.expect("read");
    assert_eq!(&reply, b"after");
}

#[cfg(windows)]
#[test]
fn pipe_owner_does_not_default_to_the_administrators_group() {
    use interprocess::os::windows::security_descriptor::AsSecurityDescriptorExt;
    use windows_sys::Win32::Security::{IsWellKnownSid, WinBuiltinAdministratorsSid};

    let descriptor = windows::pipe_security().unwrap();
    let (owner, defaulted) = descriptor.owner().unwrap();
    // Require an explicit owner even on CI where the token default happens to be the user.
    assert!(!owner.is_null() && !defaulted);
    // SAFETY: the descriptor owns the SID for the duration of this call.
    assert_eq!(
        unsafe { IsWellKnownSid(owner.cast_mut(), WinBuiltinAdministratorsSid) },
        0
    );
}

#[cfg(windows)]
#[test]
fn the_pipe_is_named_per_user_and_path() {
    let path_a = r"C:\Users\a\AppData\Local\Pled\run\daemon.sock";
    let a = Endpoint::new(path_a);
    let b = Endpoint::new(r"C:\Users\b\AppData\Local\Pled\run\daemon.sock");
    let name = a.to_string();

    assert!(name.starts_with(r"\\.\pipe\pled-"), "{name}");
    assert_eq!(name, Endpoint::new(path_a).to_string());
    assert_ne!(name, b.to_string());
}

#[cfg(unix)]
fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// The socket is `0600` the moment it exists at the endpoint, and no temporary name is left.
#[cfg(unix)]
#[tokio::test]
async fn a_fresh_socket_is_private_and_leaves_no_temp_file() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().expect("tempdir");
    let endpoint = endpoint(dir.path());
    let _listener = bind(&endpoint).expect("bind");

    let mode = std::fs::metadata(endpoint.path())
        .expect("socket metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(names_in(dir.path()), ["daemon.sock"]);
}

/// A bind that fails after the temporary socket exists removes it and its staging directory.
#[cfg(unix)]
#[tokio::test]
async fn a_failed_bind_cleans_up_the_temp_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let endpoint = endpoint(dir.path());
    // A non-empty directory cannot be replaced by `rename`.
    std::fs::create_dir(endpoint.path()).expect("dir");
    std::fs::write(endpoint.path().join("keep"), b"x").expect("file");

    assert!(bind(&endpoint).is_err());
    assert_eq!(names_in(dir.path()), ["daemon.sock"]);
}
