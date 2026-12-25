use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::ToolCtx;
use crate::test_support::{StubToolHost, stub_ctx};

fn ctx_in(dir: &std::path::Path) -> crate::ToolCtx {
    let mut ctx = stub_ctx(Arc::new(StubToolHost::default()));
    ctx.cwd = dir.to_path_buf();
    ctx
}

#[tokio::test]
async fn a_limit_cut_listing_ends_with_the_continuation_offset() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let text: String = (1..=10).map(|i| format!("line {i}\n")).collect();
    tokio::fs::write(tmp.path().join("f.txt"), text)
        .await
        .expect("write");
    let ctx = ctx_in(tmp.path());

    let out = ReadTool
        .call(
            json!({"path": "f.txt", "offset": 3, "limit": 4, "anchors": false}),
            &ctx,
        )
        .await
        .expect("read");

    assert!(out.content.contains("6\tline 6"));
    assert!(!out.content.contains("line 7"));
    assert!(
        out.content.contains(
            "— 4 more lines (10 total; pass limit up to 2000 for more); read with offset=7"
        ),
        "content: {}",
        out.content
    );

    // Reading to the end of the file appends nothing.
    let out = ReadTool
        .call(
            json!({"path": "f.txt", "offset": 7, "anchors": false}),
            &ctx,
        )
        .await
        .expect("read tail");
    assert!(out.content.contains("10\tline 10"));
    assert!(
        !out.content.contains("more line"),
        "content: {}",
        out.content
    );

    // An offset past the end has nothing to continue into either.
    let out = ReadTool
        .call(json!({"path": "f.txt", "offset": 50}), &ctx)
        .await
        .expect("read past end");
    assert!(
        !out.content.contains("more line"),
        "content: {}",
        out.content
    );
}

#[tokio::test]
async fn a_single_remaining_line_is_singular() {
    let tmp = tempfile::tempdir().expect("tempdir");
    tokio::fs::write(tmp.path().join("f.txt"), "a\nb\n")
        .await
        .expect("write");
    let ctx = ctx_in(tmp.path());

    let out = ReadTool
        .call(json!({"path": "f.txt", "limit": 1}), &ctx)
        .await
        .expect("read");
    assert!(
        out.content.contains(
            "— 1 more line (2 total; pass limit up to 2000 for more); read with offset=2"
        ),
        "content: {}",
        out.content
    );
}

#[tokio::test]
async fn a_file_without_a_trailing_newline_still_yields_its_last_line() {
    let tmp = tempfile::tempdir().expect("tempdir");
    tokio::fs::write(tmp.path().join("f.txt"), "a\nb")
        .await
        .expect("write");
    let ctx = ctx_in(tmp.path());

    let out = ReadTool
        .call(json!({"path": "f.txt", "anchors": false}), &ctx)
        .await
        .expect("read");

    assert!(out.content.contains("1\ta"), "{}", out.content);
    assert!(out.content.contains("2\tb"), "{}", out.content);
    assert!(
        !out.content.contains("more line"),
        "content: {}",
        out.content
    );
}

#[tokio::test]
async fn carriage_returns_are_stripped_and_empty_files_read_empty() {
    let tmp = tempfile::tempdir().expect("tempdir");
    tokio::fs::write(tmp.path().join("crlf.txt"), "a\r\nb\r\n")
        .await
        .expect("write");
    tokio::fs::write(tmp.path().join("empty.txt"), "")
        .await
        .expect("write");
    let ctx = ctx_in(tmp.path());

    let out = ReadTool
        .call(json!({"path": "crlf.txt", "anchors": false}), &ctx)
        .await
        .expect("read");
    assert!(out.content.contains("1\ta\n"), "{:?}", out.content);
    assert!(!out.content.contains('\r'), "{:?}", out.content);

    let out = ReadTool
        .call(json!({"path": "empty.txt"}), &ctx)
        .await
        .expect("read");
    assert_eq!(out.content, "");
}

#[tokio::test]
async fn a_scan_cut_by_the_cap_says_so_and_never_shows_half_a_line() {
    let tmp = tempfile::tempdir().expect("tempdir");
    // 81-byte lines, so a line straddles the 64 KiB chunk and the cap lands
    // mid-line rather than on a boundary.
    let line = format!("{}\n", "x".repeat(80));
    let count = MAX_READ_BYTES as usize / 81 + 512;
    let mut filler = String::with_capacity(count * 81);
    for _ in 0..count {
        filler.push_str(&line);
    }
    tokio::fs::write(tmp.path().join("huge.txt"), filler.as_bytes())
        .await
        .expect("write");
    let ctx = ctx_in(tmp.path());

    // The tool applies no char cap (the turn loop does), so what is left is exactly
    // what the scan produced: a leaked fragment here would be a half-read line.
    let out = ReadTool
        .call(json!({"path": "huge.txt", "anchors": false}), &ctx)
        .await
        .expect("read");

    assert!(
        out.content.contains("byte read cap"),
        "content tail: {}",
        &out.content[out.content.len().saturating_sub(200)..]
    );
    assert!(out.content.contains("1\t"), "first line must be there");
    // The window is the first 400 lines; nothing past the scan cap leaks in.
    assert!(
        out.content.contains("400\t"),
        "listing stops at the line cap"
    );
    let listing = out.content.split("— ").next().unwrap_or_default();
    let shown = listing.lines().count();
    assert_eq!(shown, 400, "every listed line must be a whole numbered one");
    for entry in listing.lines() {
        assert!(
            entry.contains('\t'),
            "a cut line leaked into the output: {entry:?}"
        );
    }

    let capped = ReadTool
        .call(json!({"path": "huge.txt"}), &ctx)
        .await
        .expect("read");
    assert!(
        capped.content.contains("byte read cap"),
        "the cap note must survive the char cap"
    );
}

#[tokio::test]
async fn a_non_regular_file_is_refused_before_it_can_block() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let fifo = tmp.path().join("pipe");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if !made {
        return;
    }
    let ctx = ctx_in(tmp.path());

    let err = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        ReadTool.call(json!({"path": "pipe"}), &ctx),
    )
    .await
    .expect("read must not hang on a fifo")
    .expect_err("a fifo is not readable");

    assert!(format!("{err}").contains("not a regular file"), "{err}");
}

#[tokio::test]
async fn reading_a_secret_file_asks_with_exec_confirm() {
    let tmp = tempfile::tempdir().expect("tempdir");
    tokio::fs::write(tmp.path().join(".env"), "TOKEN=abc\n")
        .await
        .expect("write");
    tokio::fs::write(tmp.path().join("notes.txt"), "hi\n")
        .await
        .expect("write");
    let host = Arc::new(StubToolHost::default());
    let mut ctx = stub_ctx(host.clone());
    ctx.cwd = tmp.path().to_path_buf();

    // A secret read records an Exec/Confirm permission draft before reading.
    ReadTool
        .call(json!({"path": ".env"}), &ctx)
        .await
        .expect("read .env");
    {
        let drafts = host.drafts.lock().unwrap_or_else(|p| p.into_inner());
        assert_eq!(drafts.len(), 1, "a secret read must ask once");
        assert_eq!(drafts[0].tool_kind, Some(ToolKind::Exec));
        assert_eq!(drafts[0].risk, Some(pled_harness_risk::RiskLevel::Confirm));
    }

    // An ordinary file is read without a prompt.
    ReadTool
        .call(json!({"path": "notes.txt"}), &ctx)
        .await
        .expect("read notes.txt");
    let drafts_len = host.drafts.lock().unwrap_or_else(|p| p.into_inner()).len();
    assert_eq!(drafts_len, 1, "an ordinary read must not ask");
}

#[tokio::test]
async fn a_denied_secret_read_is_refused() {
    let tmp = tempfile::tempdir().expect("tempdir");
    tokio::fs::write(tmp.path().join(".env"), "TOKEN=abc\n")
        .await
        .expect("write");
    let host = Arc::new(StubToolHost::default());
    *host.decision.lock().unwrap_or_else(|p| p.into_inner()) =
        pled_harness_types::state::PermissionDecision::Deny;
    let mut ctx = stub_ctx(host.clone());
    ctx.cwd = tmp.path().to_path_buf();

    let err = ReadTool
        .call(json!({"path": ".env"}), &ctx)
        .await
        .expect_err("a denied secret read is refused");
    assert!(matches!(err, ToolError::Denied(_)), "{err:?}");
}

/// A session over `cwd` whose user attached `attached`, and the drafts it was asked.
fn attached_ctx(
    cwd: &std::path::Path,
    attached: Vec<std::path::PathBuf>,
) -> (ToolCtx, Arc<StubToolHost>) {
    let host = Arc::new(StubToolHost {
        attached,
        ..StubToolHost::default()
    });
    let mut ctx = stub_ctx(host.clone());
    ctx.cwd = cwd.to_path_buf();
    (ctx, host)
}

fn asked(host: &StubToolHost) -> usize {
    host.drafts.lock().unwrap_or_else(|p| p.into_inner()).len()
}

/// Whether the `n`th permission request told the host the file was attached.
fn marked_attached(host: &StubToolHost, n: usize) -> bool {
    host.drafts.lock().unwrap_or_else(|p| p.into_inner())[n].user_attached
}

#[tokio::test]
async fn an_attached_secret_goes_to_the_host_marked_even_outside_the_cwd() {
    let cwd = tempfile::tempdir().expect("cwd");
    let outside = tempfile::tempdir().expect("outside");
    let mine = outside.path().join("proj");
    let sibling = outside.path().join("other");
    tokio::fs::create_dir_all(&mine).await.expect("dir");
    tokio::fs::create_dir_all(&sibling).await.expect("dir");
    tokio::fs::write(mine.join(".env"), "TOKEN=abc\n")
        .await
        .expect("write");
    tokio::fs::write(sibling.join(".env"), "TOKEN=def\n")
        .await
        .expect("write");
    let (ctx, host) = attached_ctx(cwd.path(), vec![mine.join(".env")]);

    let out = ReadTool
        .call(json!({"path": mine.join(".env").to_string_lossy()}), &ctx)
        .await
        .expect("read the attached secret");
    assert!(out.content.contains("TOKEN=abc"), "{}", out.content);
    // The host still decides (deny rules, Plan mode); it is only told what the user did.
    assert_eq!(asked(&host), 1);
    assert!(marked_attached(&host, 0), "attaching it was the consent");

    // A secret next to it was not attached: the normal prompt applies.
    ReadTool
        .call(
            json!({"path": sibling.join(".env").to_string_lossy()}),
            &ctx,
        )
        .await
        .expect("read the sibling");
    assert_eq!(asked(&host), 2);
    assert!(!marked_attached(&host, 1), "a sibling path is not marked");
}

#[tokio::test]
async fn a_folder_grants_nothing_to_the_secrets_inside_it() {
    let cwd = tempfile::tempdir().expect("cwd");
    let outside = tempfile::tempdir().expect("outside");
    let folder = outside.path().join("inbox");
    tokio::fs::create_dir_all(folder.join("deep"))
        .await
        .expect("dir");
    tokio::fs::write(folder.join("deep/.env"), "K=v\n")
        .await
        .expect("write");
    let (ctx, host) = attached_ctx(cwd.path(), vec![folder.clone()]);

    ReadTool
        .call(
            json!({"path": folder.join("deep/.env").to_string_lossy()}),
            &ctx,
        )
        .await
        .expect("read inside");
    assert_eq!(asked(&host), 1, "the secret inside a folder still asks");
    assert!(!marked_attached(&host, 0));
}

#[tokio::test]
async fn pleds_own_secrets_and_proc_ask_even_when_attached() {
    let cwd = tempfile::tempdir().expect("cwd");
    let home = tempfile::tempdir().expect("home");
    let own = home.path().join("pled/providers.toml");
    tokio::fs::create_dir_all(own.parent().expect("parent"))
        .await
        .expect("dir");
    tokio::fs::write(&own, "key = 'x'\n").await.expect("write");
    let mut attached = vec![own.clone()];
    if cfg!(target_os = "linux") {
        attached.push(std::path::PathBuf::from("/proc/self/environ"));
    }
    let (ctx, host) = attached_ctx(cwd.path(), attached);
    // Deny: nothing of the process environment is read by this test.
    *host.decision.lock().unwrap_or_else(|p| p.into_inner()) =
        pled_harness_types::state::PermissionDecision::Deny;

    let mut paths = vec![own.to_string_lossy().into_owned()];
    if cfg!(target_os = "linux") {
        paths.push("/proc/self/environ".to_owned());
    }
    for (n, path) in paths.iter().enumerate() {
        let err = ReadTool
            .call(json!({ "path": path }), &ctx)
            .await
            .expect_err("denied");
        assert!(matches!(err, ToolError::Denied(_)), "{path}: {err:?}");
        assert_eq!(asked(&host), n + 1, "{path} asks");
        assert!(!marked_attached(&host, n), "{path} is never marked");
    }
}

#[tokio::test]
async fn a_denied_secret_stays_denied_for_an_unattached_path_only() {
    let cwd = tempfile::tempdir().expect("cwd");
    tokio::fs::write(cwd.path().join(".env"), "K=v\n")
        .await
        .expect("write");
    let (ctx, host) = attached_ctx(cwd.path(), vec![cwd.path().join("elsewhere")]);
    *host.decision.lock().unwrap_or_else(|p| p.into_inner()) =
        pled_harness_types::state::PermissionDecision::Deny;
    let err = ReadTool
        .call(json!({"path": ".env"}), &ctx)
        .await
        .expect_err("not attached, so the user's no stands");
    assert!(matches!(err, ToolError::Denied(_)), "{err:?}");
}

#[tokio::test]
async fn an_evicted_upload_says_it_is_no_longer_stored() {
    let cwd = tempfile::tempdir().expect("cwd");
    let uploads = tempfile::tempdir().expect("uploads");
    let host = Arc::new(StubToolHost {
        upload_root: Some(uploads.path().to_path_buf()),
        ..StubToolHost::default()
    });
    let mut ctx = stub_ctx(host);
    ctx.cwd = cwd.path().to_path_buf();
    let gone = uploads.path().join("ab".repeat(32)).join("report.docx");

    let err = ReadTool
        .call(json!({"path": gone.to_string_lossy()}), &ctx)
        .await
        .expect_err("the file is gone");
    let text = err.to_string();
    assert!(text.contains("no longer stored"), "{text}");
    assert!(text.contains("attach it again"), "{text}");

    // A missing file elsewhere keeps the plain error.
    let err = ReadTool
        .call(json!({"path": "missing.txt"}), &ctx)
        .await
        .expect_err("missing");
    assert!(!err.to_string().contains("no longer stored"), "{err}");
}

/// A text file of `lines` lines, `line N` on line N (1-based).
fn numbered_text(lines: usize) -> String {
    (1..=lines).map(|i| format!("line {i}\n")).collect()
}

async fn setup(name: &str, bytes: &[u8]) -> (tempfile::TempDir, ToolCtx, Arc<StubToolHost>) {
    let tmp = tempfile::tempdir().expect("tempdir");
    tokio::fs::write(tmp.path().join(name), bytes)
        .await
        .expect("write");
    let host = Arc::new(StubToolHost::default());
    let mut ctx = stub_ctx(host.clone());
    ctx.cwd = tmp.path().to_path_buf();
    ctx.output_cap_chars = 1_000_000;
    (tmp, ctx, host)
}

/// Just over the cap: numbered `line N` rows, so a ranged read can be checked by content.
fn over_cap_text() -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(MAX_READ_BYTES as usize + 64 * 1024);
    let mut n = 1usize;
    while text.len() as u64 <= MAX_READ_BYTES + 1024 {
        let _ = writeln!(text, "line {n}");
        n += 1;
    }
    debug_assert!(n > 1000);
    text
}

#[tokio::test]
async fn large_text_without_range_shows_the_head_with_a_hint() {
    let (_tmp, ctx, _host) = setup("big.txt", over_cap_text().as_bytes()).await;
    let out = ReadTool
        .call(json!({"path": "big.txt"}), &ctx)
        .await
        .expect("a file over the cap shows its first lines");
    let msg = out.content;
    assert!(msg.starts_with("1#"), "anchored from line 1");
    assert!(msg.contains("offset=401"), "hint names offset: {msg}");
    assert!(msg.contains("grep"), "hint names grep: {msg}");
}

#[tokio::test]
async fn large_text_without_range_refuses_symbol() {
    let (_tmp, ctx, _host) = setup("big.txt", over_cap_text().as_bytes()).await;
    let err = ReadTool
        .call(json!({"path": "big.txt", "symbol": "main"}), &ctx)
        .await
        .expect_err("no outline of a file over the cap");
    assert!(err.to_string().contains("offset"), "{err}");
}

#[tokio::test]
async fn large_text_with_offset_and_limit_streams_only_the_range() {
    let (_tmp, ctx, _host) = setup("big.txt", over_cap_text().as_bytes()).await;
    let out = ReadTool
        .call(
            json!({"path": "big.txt", "offset": 1000, "limit": 10}),
            &ctx,
        )
        .await
        .expect("ranged read of a large file");
    let text = out.content;
    let rows: Vec<&str> = text.lines().collect();
    assert_eq!(rows.len(), 10);
    assert!(
        rows[0].starts_with("1000#"),
        "anchored from offset: {}",
        rows[0]
    );
    assert!(rows[0].ends_with("| line 1000"), "row content: {}", rows[0]);
    assert!(rows[9].ends_with("| line 1009"), "row content: {}", rows[9]);
}

#[tokio::test]
async fn large_text_with_symbol_is_still_rejected_when_ranged() {
    let (_tmp, ctx, _host) = setup("big.txt", over_cap_text().as_bytes()).await;
    let err = ReadTool
        .call(
            json!({"path": "big.txt", "offset": 1, "symbol": "main"}),
            &ctx,
        )
        .await
        .expect_err("symbol cannot combine with offset");
    assert!(err.to_string().contains("cannot be combined"), "{err}");
}

#[test]
fn sparse_binary_and_oversized_image_stop_after_the_sniff() {
    use std::io::{Seek, Write};
    for (prefix, reason) in [
        (b"\0binary".as_slice(), "binary"),
        (b"\x89PNG\r\n\x1a\n", "image file"),
    ] {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(prefix).unwrap();
        file.set_len(1 << 30).unwrap();
        file.rewind().unwrap();
        let err = load_file(&mut file, &ReadInput::default()).err().unwrap();
        assert!(err.to_string().contains(reason), "{err}");
        assert_eq!(file.stream_position().unwrap(), BINARY_SNIFF_BYTES as u64);
    }
}

#[tokio::test]
async fn huge_line_is_refused_but_skipping_it_still_reaches_the_next_line() {
    let mut bytes = vec![b'x'; MAX_READ_BYTES as usize + 1];
    bytes.extend_from_slice(b"\nnext\r\n");
    let (_tmp, ctx, _) = setup("long.txt", &bytes).await;
    let err = ReadTool
        .call(json!({"path":"long.txt","limit":1}), &ctx)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("line"), "{err}");
    let out = ReadTool
        .call(
            json!({"path":"long.txt","offset":2,"limit":1,"anchors":false}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(out.content, "2\tnext");
}

#[tokio::test]
async fn streamed_window_is_bounded_even_with_an_explicit_huge_limit() {
    let text = format!("{}\n", "x".repeat(1023)).repeat(8200);
    let (_tmp, ctx, _) = setup("many.txt", text.as_bytes()).await;
    let out = ReadTool
        .call(
            json!({"path":"many.txt","limit":1000000,"anchors":false}),
            &ctx,
        )
        .await
        .unwrap();
    assert!(out.content.len() < 2 * 1024 * 1024);
    assert!(out.content.contains("offset="));
    assert!(
        out.content
            .lines()
            .next()
            .unwrap()
            .ends_with(&"x".repeat(1023))
    );
}

#[tokio::test]
async fn only_complete_rows_survive_character_and_byte_cuts() {
    // Each line has its number, a tab, three chars of text, then LF.
    let text = "abc\n".repeat(12);
    let (_tmp, ctx, host) = setup("f.txt", text.as_bytes()).await;
    let mut out = ReadTool
        .call(json!({"path":"f.txt","anchors":false}), &ctx)
        .await
        .unwrap();
    // 26 head chars, 14 tail: four complete rows at the front and two at the end.
    let text = out.reads.cap_chars(&out.content, 40);
    assert!(text.starts_with("1\tabc\n2\tabc\n"));
    assert!(text.ends_with("12\tabc"));
    assert!(out.reads.confirm(&ctx).is_empty());
    assert_eq!(
        host.ledger.calls(),
        ["lock 1", "read f.txt 0..4", "read f.txt 10..12"]
    );

    let (_tmp, ctx, host) = setup("u.txt", "界界界\n".repeat(12).as_bytes()).await;
    let mut out = ReadTool
        .call(json!({"path":"u.txt","anchors":false}), &ctx)
        .await
        .unwrap();
    let text = out.reads.cap_chars(&out.content, 100);
    let text = out.reads.cap_bytes(text, 102);
    assert!(text.starts_with("1\t界界界\n2\t界界界\n"));
    assert!(text.ends_with("12\t界界界"));
    assert!(out.reads.confirm(&ctx).is_empty());
    assert_eq!(
        host.ledger.calls(),
        ["lock 1", "read u.txt 0..3", "read u.txt 11..12"]
    );
}

#[tokio::test]
async fn shortened_hashline_does_not_confirm_the_long_source_row() {
    let text = format!("head\n{}\ntail\n", "a".repeat(2500));
    let (_tmp, ctx, host) = setup("wide.txt", text.as_bytes()).await;
    let out = ReadTool
        .call(json!({"path":"wide.txt","anchors":true}), &ctx)
        .await
        .unwrap();
    assert!(out.content.contains("500 more chars"));
    assert!(out.reads.confirm(&ctx).is_empty());
    assert_eq!(
        host.ledger.calls(),
        ["lock 1", "read wide.txt 0..1", "read wide.txt 2..3"]
    );
}

#[tokio::test]
async fn large_binary_keeps_the_binary_refusal() {
    let mut bytes = vec![b'a'; MAX_READ_BYTES as usize + 16];
    bytes[10] = 0;
    let (_tmp, ctx, _host) = setup("big.bin", &bytes).await;
    let err = ReadTool
        .call(json!({"path": "big.bin"}), &ctx)
        .await
        .expect_err("binary files are refused");
    assert!(err.to_string().contains("binary"), "{err}");
}

#[tokio::test]
async fn small_file_reads_are_unchanged() {
    let (_tmp, ctx, _host) = setup("small.txt", numbered_text(5).as_bytes()).await;
    let out = ReadTool
        .call(json!({"path": "small.txt", "offset": 2, "limit": 2}), &ctx)
        .await
        .expect("small ranged read");
    let text = out.content;
    let rows: Vec<&str> = text.lines().collect();
    assert_eq!(rows.len(), 3);
    assert!(rows[0].starts_with("2#"), "{}", rows[0]);
    assert!(rows[1].ends_with("| line 3"), "{}", rows[1]);
    assert_eq!(
        rows[2],
        "— 2 more lines (5 total; pass limit up to 2000 for more); read with offset=4"
    );
}

#[test]
fn read_line_range_matches_str_lines_splitting() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("crlf.txt");
    std::fs::write(&path, b"a\r\nb\n\nc\r").expect("write");
    let reader = || std::io::BufReader::new(std::fs::File::open(&path).unwrap());
    let (got, _) = file::read_line_range(reader(), 1, 10).expect("range");
    assert_eq!(got, vec!["a", "b", "", "c\r"]);
    let (tail, _) = file::read_line_range(reader(), 3, 1).expect("range");
    assert_eq!(tail, vec![""]);
}

/// Anchors by default only for a caller that can edit by them: Plan mode and a tool
/// set without `edit`/`multi_edit` read plain numbered lines, an explicit flag wins.
#[tokio::test]
async fn anchors_default_to_whether_the_caller_can_edit_by_them() {
    let tmp = tempfile::tempdir().expect("tempdir");
    tokio::fs::write(tmp.path().join("f.txt"), "alpha\n")
        .await
        .expect("write");
    let read_only = crate::ToolRegistry::new().with(Arc::new(ReadTool));
    let editing = read_only
        .clone()
        .with(Arc::new(crate::builtin::edit::EditTool));
    let anchored = |content: &str| content.contains("#") && content.contains("| alpha");

    let mut ctx = ctx_in(tmp.path());
    ctx.tools = editing.clone();
    let out = ReadTool
        .call(json!({"path": "f.txt"}), &ctx)
        .await
        .expect("read");
    assert!(anchored(&out.content), "{}", out.content);

    ctx.tools = read_only;
    let out = ReadTool
        .call(json!({"path": "f.txt"}), &ctx)
        .await
        .expect("read");
    assert!(out.content.contains("1\talpha"), "{}", out.content);
    let out = ReadTool
        .call(json!({"path": "f.txt", "anchors": true}), &ctx)
        .await
        .expect("read");
    assert!(anchored(&out.content), "{}", out.content);

    ctx.tools = editing;
    ctx.mode = pled_harness_types::Mode::Plan;
    let out = ReadTool
        .call(json!({"path": "f.txt"}), &ctx)
        .await
        .expect("read");
    assert!(out.content.contains("1\talpha"), "{}", out.content);
}

#[tokio::test]
async fn plain_numbering_is_unpadded_and_clips_over_long_lines() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let long = "x".repeat(MAX_DISPLAY_CHARS + 500);
    tokio::fs::write(tmp.path().join("f.txt"), format!("a\n{long}\nb\n"))
        .await
        .expect("write");
    let ctx = ctx_in(tmp.path());

    let out = ReadTool
        .call(json!({"path": "f.txt", "anchors": false}), &ctx)
        .await
        .expect("read");

    let rows: Vec<&str> = out.content.lines().collect();
    assert_eq!(rows[0], "1\ta");
    assert_eq!(rows[2], "3\tb");
    assert_eq!(
        rows[1],
        format!("2\t{}… [truncated]", "x".repeat(MAX_DISPLAY_CHARS))
    );
}

#[tokio::test]
async fn omitted_limit_defaults_to_400_while_explicit_limit_2000_still_works() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let text: String = (1..=2_200).map(|i| format!("line {i}\n")).collect();
    tokio::fs::write(tmp.path().join("many.txt"), text)
        .await
        .expect("write");
    let ctx = ctx_in(tmp.path());

    let default_out = ReadTool
        .call(json!({"path": "many.txt", "anchors": false}), &ctx)
        .await
        .expect("default read");
    let default_body = default_out.content.split("\n— ").next().unwrap_or_default();
    assert_eq!(default_body.lines().count(), 400);
    assert!(
        default_out.content.contains(
            "1800 more lines (2200 total; pass limit up to 2000 for more); read with offset=401"
        ),
        "{}",
        default_out.content
    );

    let explicit_out = ReadTool
        .call(
            json!({"path": "many.txt", "limit": 2000, "anchors": false}),
            &ctx,
        )
        .await
        .expect("explicit read");
    let explicit_body = explicit_out
        .content
        .split("\n— ")
        .next()
        .unwrap_or_default();
    assert_eq!(explicit_body.lines().count(), 2000);
    assert!(
        explicit_out.content.contains(
            "200 more lines (2200 total; pass limit up to 2000 for more); read with offset=2001"
        ),
        "{}",
        explicit_out.content
    );
}
