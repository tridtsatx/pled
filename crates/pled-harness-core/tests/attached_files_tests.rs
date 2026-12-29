//! Files a message attaches: the model gets one reference line per file (never the content),
//! the main agent's read-only tools take exactly an attached file without the secret prompt
//! (never a folder's contents, never in a subagent), the allowlist is written only when the
//! message is admitted and survives a resume, and a paired device sends its files as uploads.

// Windows: this test binary is also the `pled shell-worker` its tasks run in.
#[cfg(windows)]
#[path = "../src/test_worker.rs"]
mod test_worker;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pled_harness_config::Paths;
use pled_harness_core::core::{Core, CoreDeps};
use pled_harness_core::host::SessionHost;
use pled_harness_core::path_read::Caller;
use pled_harness_core::uploads::UploadScope;
use pled_harness_exec::TaskManager;
use pled_harness_image::store::hash_hex;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::mock::{MockProvider, MockResponse};
use pled_harness_store::Store;
use pled_harness_tools::{ToolHost, ToolRegistry};
use pled_harness_types::{
    AgentId, Attach, Config, Event, FileAttachment, FileKind, ModelRoute, Reply, Request,
    SessionId, TranscriptKind, TurnStop, UPLOAD_CHUNK_BYTES,
};

struct Harness {
    core: Arc<Core>,
    mock: Arc<MockProvider>,
    tmp: tempfile::TempDir,
    paths: Paths,
}

async fn harness() -> Harness {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::under(tmp.path());
    let mock = Arc::new(MockProvider::new("mock"));
    let mut registry = ProviderRegistry::empty();
    registry.insert(mock.clone());
    registry.set_default_route(Some(ModelRoute::new("mock", "mock-model")));
    let mut config = Config::default();
    config.provider.default = Some("mock/mock-model".to_string());
    let deps = CoreDeps {
        marketplace: Arc::new(pled_harness_plugin::marketplace::Marketplace::new(
            Arc::new(pled_harness_plugin::marketplace::HttpFetcher::new()),
            paths.cache_dir.join("marketplace"),
            paths.cache_dir.join("plugins"),
            pled_harness_plugin::marketplace::cache::DEFAULT_TTL_SECS,
        )),
        config: Arc::new(config),
        paths: paths.clone(),
        providers: Arc::new(registry),
        tools: ToolRegistry::new(),
        tasks: TaskManager::new(
            tmp.path().to_path_buf(),
            pled_harness_types::ExecConfig::default(),
        ),
        mcp: McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        store: Store::open_in_memory().unwrap(),
        app_version: "0.1.0-test".into(),
        skills: Arc::new(pled_harness_skills::SkillRegistry::default()),
    };
    let core = Core::new(deps).await;
    Harness {
        core,
        mock,
        tmp,
        paths,
    }
}

impl Harness {
    /// A project folder with the files under test, and a session working in it.
    async fn session(&self) -> (SessionId, PathBuf) {
        let cwd = self.tmp.path().join("project");
        std::fs::create_dir_all(&cwd).unwrap();
        let id = self
            .core
            .open_session(Attach::New {
                cwd: cwd.clone(),
                model: Some(ModelRoute::new("mock", "mock-model")),
                effort: None,
                mode: None,
                profile: None,
                max_turns: None,
                max_budget_usd: None,
            })
            .await
            .unwrap();
        (id, cwd)
    }

    /// Sends `text` with `files` and waits for the turn the mock answers it with.
    async fn send(
        &self,
        id: &SessionId,
        text: &str,
        files: Vec<FileAttachment>,
        caller: Caller,
    ) -> Reply {
        self.send_as(id, text, files, caller, None).await
    }

    /// [`Self::send`] for a message with an id of its own (a client that retries).
    async fn send_as(
        &self,
        id: &SessionId,
        text: &str,
        files: Vec<FileAttachment>,
        caller: Caller,
        message_id: Option<&str>,
    ) -> Reply {
        self.mock.push(MockResponse::Text("noted".into()));
        let mut rx = self.core.subscribe(id).unwrap();
        let reply = self
            .core
            .handle_from(
                id,
                Request::UserMessage {
                    text: text.into(),
                    images: Vec::new(),
                    message_id: message_id.map(str::to_owned),
                    attachments: Vec::new(),
                    files,
                },
                caller,
            )
            .await;
        if matches!(reply, Reply::Ok) {
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if let Ok((_, Event::TurnEnded { stop, .. })) = rx.recv().await {
                        assert_eq!(stop, TurnStop::Completed);
                        break;
                    }
                }
            })
            .await
            .expect("the turn ends");
        }
        reply
    }

    fn first_user_message(&self, id: &SessionId) -> pled_harness_types::Message {
        let session = self.core.session(id).unwrap();
        let agent = session.main_agent().unwrap();
        let messages = agent.history.lock().unwrap().messages.clone();
        (*messages[0]).clone()
    }
}

fn path_attachment(path: &Path) -> FileAttachment {
    FileAttachment::Path {
        path: path.to_string_lossy().into_owned(),
    }
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[tokio::test(flavor = "multi_thread")]
async fn each_kind_becomes_one_reference_line_and_no_content_is_inlined() {
    let h = harness().await;
    let (id, cwd) = h.session().await;
    let outside = h.tmp.path().join("elsewhere");
    let text = write(&cwd, "notes.txt", b"SECRET-BODY-MARKER line one\n");
    let pdf = write(&outside, "report.pdf", b"%PDF-1.7 SECRET-BODY-MARKER");
    let blob = write(&cwd, "blob.dat", &[0, 1, 2, 0, 255]);
    let folder = outside.join("inbox");
    write(&folder, "a.txt", b"SECRET-BODY-MARKER");

    let reply = h
        .send(
            &id,
            "look at these",
            vec![
                path_attachment(&text),
                path_attachment(&pdf),
                path_attachment(&blob),
                path_attachment(&folder),
            ],
            Caller::Local,
        )
        .await;
    assert_eq!(reply, Reply::Ok);

    let message = h.first_user_message(&id);
    let body = message.text();
    assert!(body.starts_with("look at these\n\n<attachment "), "{body}");
    assert!(
        !body.contains("SECRET-BODY-MARKER"),
        "content must stay out: {body}"
    );
    let lines: Vec<&str> = body
        .lines()
        .filter(|l| l.starts_with("<attachment "))
        .collect();
    assert_eq!(lines.len(), 4, "{body}");
    assert!(lines[0].contains("name=\"notes.txt\"") && lines[0].contains("type=\"text\""));
    assert!(lines[1].contains("name=\"report.pdf\"") && lines[1].contains("type=\"pdf\""));
    assert!(
        lines[1].contains(&format!(
            "path=\"{}\"",
            pdf.canonicalize().unwrap().display()
        )),
        "outside the cwd, as it resolves"
    );
    assert!(lines[2].contains("type=\"binary\"") && lines[2].contains("size=\"5 B\""));
    assert!(lines[3].contains("name=\"inbox\"") && lines[3].contains("type=\"dir\""));
    assert!(!lines[3].contains("size="));
    assert!(lines.iter().all(|l| l.ends_with("/>")));

    let kinds: Vec<FileKind> = message.meta.files.iter().map(|f| f.kind).collect();
    assert_eq!(
        kinds,
        vec![
            FileKind::Text,
            FileKind::Pdf,
            FileKind::Binary,
            FileKind::Dir
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_transcript_shows_the_files_as_chips_live_and_after_reload() {
    let h = harness().await;
    let (id, cwd) = h.session().await;
    let file = write(&cwd, "deck.pptx", b"PK-not-really");

    let reply = h
        .send(&id, "see deck", vec![path_attachment(&file)], Caller::Local)
        .await;
    assert_eq!(reply, Reply::Ok);

    let reply = h
        .core
        .handle(
            &id,
            Request::GetHistory {
                agent: AgentId::main(),
                before_seq: None,
                limit: 50,
            },
        )
        .await;
    let Reply::History { items, .. } = reply else {
        panic!("history, got {reply:?}");
    };
    let user = items
        .iter()
        .find_map(|item| match &item.kind {
            TranscriptKind::User { text } => Some(text.clone()),
            _ => None,
        })
        .expect("the user row");
    assert_eq!(
        user, "see deck",
        "the reference lines are not part of what the user typed"
    );
    let files = items
        .iter()
        .find_map(|item| match &item.kind {
            TranscriptKind::Files { files } => Some(files.clone()),
            _ => None,
        })
        .expect("a Files row");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "deck.pptx");
    assert_eq!(files[0].kind, FileKind::Pptx);

    // Rebuilt from the stored history, as a resume does.
    let session = h.core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let messages: Vec<(u64, Arc<pled_harness_types::Message>)> = agent
        .history
        .lock()
        .unwrap()
        .messages
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, m)| (i as u64, m))
        .collect();
    let rebuilt = pled_harness_core::transcript::history_to_items(&AgentId::main(), &messages);
    assert!(
        rebuilt.iter().any(
            |row| matches!(&row.item.kind, TranscriptKind::User { text } if text == "see deck")
        )
    );
    assert!(
        rebuilt.iter().any(
            |row| matches!(&row.item.kind, TranscriptKind::Files { files } if files.len() == 1)
        )
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_attached_file_is_allowed_never_a_folder_and_it_survives_a_resume() {
    let h = harness().await;
    let (id, cwd) = h.session().await;
    let outside = h.tmp.path().join("elsewhere");
    let attached_file = write(&outside, ".env", b"TOKEN=1");
    let sibling = write(&outside, ".env.local", b"TOKEN=2");
    let folder = outside.join("inbox");
    let inside = write(&folder.join("deep"), ".env", b"x");
    let beside = write(&outside.join("inbox2"), "x.txt", b"x");

    let reply = h
        .send(
            &id,
            "",
            vec![path_attachment(&attached_file), path_attachment(&folder)],
            Caller::Local,
        )
        .await;
    assert_eq!(reply, Reply::Ok, "a message may be only files");
    let _ = cwd;

    let check = |core: &Arc<Core>| {
        let session = core.session(&id).unwrap();
        assert!(session.path_attached(&attached_file));
        assert!(
            !session.path_attached(&inside),
            "a secret inside an attached folder still asks"
        );
        assert!(!session.path_attached(&folder), "a folder grants nothing");
        assert!(
            !session.path_attached(&sibling),
            "a sibling file is not attached"
        );
        assert!(!session.path_attached(&beside));
        assert!(!session.path_attached(&outside));
        // A `..` detour to the attached file is not matched, nor is a path that is gone.
        assert!(!session.path_attached(&folder.join("../.env")));
        assert!(!session.path_attached(&outside.join("missing/.env")));
    };
    check(&h.core);

    h.core.close_session(&id).await;
    assert_eq!(
        h.core
            .open_session(Attach::Resume {
                session: id.clone()
            })
            .await
            .unwrap(),
        id
    );
    check(&h.core);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_symlinked_folder_does_not_allow_the_disk_behind_it() {
    let h = harness().await;
    let (id, cwd) = h.session().await;
    // `docs` inside the project points at a folder of secrets elsewhere (or at `/`).
    let secrets = h.tmp.path().join("vault");
    let secret = write(&secrets, ".env", b"TOKEN=1");
    std::os::unix::fs::symlink(&secrets, cwd.join("docs")).unwrap();
    std::os::unix::fs::symlink("/", cwd.join("root")).unwrap();

    let reply = h
        .send(
            &id,
            "look",
            vec![
                path_attachment(&cwd.join("docs")),
                path_attachment(&cwd.join("root")),
            ],
            Caller::Local,
        )
        .await;
    assert_eq!(reply, Reply::Ok);
    let session = h.core.session(&id).unwrap();
    for through in [
        cwd.join("docs/.env"),
        secret.clone(),
        cwd.join("root/etc/hostname"),
        std::path::PathBuf::from("/etc/hostname"),
    ] {
        assert!(!session.path_attached(&through), "{}", through.display());
    }
    // The line names what the folders resolve to.
    let body = h.first_user_message(&id).text();
    assert!(
        body.contains(&format!(
            "path=\"{}\"",
            secrets.canonicalize().unwrap().display()
        )),
        "{body}"
    );
    assert!(body.contains("path=\"/\""), "{body}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_symlinked_file_is_attached_as_what_it_points_to() {
    let h = harness().await;
    let (id, cwd) = h.session().await;
    let target = write(&h.tmp.path().join("vault"), ".env", b"TOKEN=1");
    let link = cwd.join("notes.txt");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let reply = h
        .send(&id, "", vec![path_attachment(&link)], Caller::Local)
        .await;
    assert_eq!(reply, Reply::Ok);
    let message = h.first_user_message(&id);
    let file = &message.meta.files[0];
    let real = target.canonicalize().unwrap();
    assert_eq!(
        file.path,
        real.to_string_lossy(),
        "the chip shows the target"
    );
    assert_eq!(file.name, ".env");
    // Reading through the link or the target is the attached file; its neighbours are not.
    let session = h.core.session(&id).unwrap();
    assert!(session.path_attached(&link));
    assert!(session.path_attached(&target));
    assert!(!session.path_attached(&write(target.parent().unwrap(), ".env.local", b"x")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_does_not_inherit_the_attachment() {
    let h = harness().await;
    let (id, _cwd) = h.session().await;
    let file = write(&h.tmp.path().join("elsewhere"), ".env", b"TOKEN=1");
    let reply = h
        .send(&id, "", vec![path_attachment(&file)], Caller::Local)
        .await;
    assert_eq!(reply, Reply::Ok);

    let session = h.core.session(&id).unwrap();
    let main = SessionHost {
        session: session.clone(),
        agent: AgentId::main(),
    };
    let sub = SessionHost {
        session,
        agent: AgentId::generate(),
    };
    assert!(main.path_attached(&file));
    assert!(!sub.path_attached(&file), "a subagent asks as before");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_is_not_admitted_grants_nothing() {
    let h = harness().await;
    let (id, cwd) = h.session().await;
    let first = write(&cwd, "first.txt", b"one");
    let second = write(&cwd, ".env", b"TOKEN=1");
    let ask = |text: &str, files: Vec<FileAttachment>| Request::UserMessage {
        text: text.into(),
        images: Vec::new(),
        message_id: Some("m-1".into()),
        attachments: Vec::new(),
        files,
    };

    h.mock.push(MockResponse::Text("noted".into()));
    let reply = h
        .core
        .handle_from(
            &id,
            ask("one", vec![path_attachment(&first)]),
            Caller::Local,
        )
        .await;
    assert_eq!(reply, Reply::Ok);
    let session = h.core.session(&id).unwrap();
    assert!(session.path_attached(&first), "an admitted message grants");

    // The same id with other content is refused after its files were resolved: no grant.
    let reply = h
        .core
        .handle_from(
            &id,
            ask("two", vec![path_attachment(&second)]),
            Caller::Local,
        )
        .await;
    let Reply::Error { message } = reply else {
        panic!("a reused id with other content must be refused");
    };
    assert!(message.contains("already used"), "{message}");
    assert!(
        !session.path_attached(&second),
        "a refused message grants nothing"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retried_message_is_answered_from_its_admission_even_when_its_upload_is_gone() {
    let h = harness().await;
    let (id, _cwd) = h.session().await;
    let hash = upload(&h, "paper.txt", b"upload body").await;
    let files = vec![FileAttachment::Upload {
        hash: hash.clone(),
        name: "paper.txt".into(),
    }];
    let message = |files: Vec<FileAttachment>| Request::UserMessage {
        text: "read it".into(),
        images: Vec::new(),
        message_id: Some("retry-1".into()),
        attachments: Vec::new(),
        files,
    };

    let first = h.send_as(
        &id,
        "read it",
        files.clone(),
        Caller::Remote,
        Some("retry-1"),
    );
    assert_eq!(first.await, Reply::Ok);
    let history_len = || {
        let session = h.core.session(&id).unwrap();
        session
            .main_agent()
            .unwrap()
            .history
            .lock()
            .unwrap()
            .messages
            .len()
    };
    let before = history_len();

    // The store let the file go (another upload pushed it out), then the client retries.
    std::fs::remove_dir_all(h.paths.uploads_dir().join(&hash)).unwrap();
    let retry = h
        .core
        .handle_from(&id, message(files.clone()), Caller::Remote)
        .await;
    assert_eq!(retry, Reply::Ok, "answered from the stored admission");
    assert_eq!(history_len(), before, "and nothing was added");

    // A different message under the same id is still refused, and so is a new id for the
    // vanished file.
    let other = h
        .core
        .handle_from(&id, message(Vec::new()), Caller::Remote)
        .await;
    assert!(matches!(other, Reply::Error { .. }), "{other:?}");
    let fresh = Request::UserMessage {
        text: "read it".into(),
        images: Vec::new(),
        message_id: Some("retry-2".into()),
        attachments: Vec::new(),
        files,
    };
    let gone = h.core.handle_from(&id, fresh, Caller::Remote).await;
    let Reply::Error { message } = gone else {
        panic!("a new message cannot attach a dropped upload");
    };
    assert!(message.contains("attach it again"), "{message}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_that_cannot_be_resolved_is_not_attached_even_spelled_the_same() {
    let h = harness().await;
    let (id, cwd) = h.session().await;
    let file = write(&cwd.join("sub"), "notes.txt", b"x");
    let reply = h
        .send(&id, "", vec![path_attachment(&file)], Caller::Local)
        .await;
    assert_eq!(reply, Reply::Ok);
    let session = h.core.session(&id).unwrap();
    assert!(session.path_attached(&file));

    // Gone: the path cannot be resolved any more, and no spelling of it matches by its text.
    std::fs::remove_file(&file).unwrap();
    assert!(!session.path_attached(&file));
    assert!(!session.path_attached(&cwd.join("sub/../sub/notes.txt")));
    assert!(!session.path_attached(&cwd.join("other/../sub/notes.txt")));
}

#[tokio::test(flavor = "multi_thread")]
async fn one_unreadable_file_refuses_the_message_and_changes_nothing() {
    let h = harness().await;
    let (id, cwd) = h.session().await;
    let good = write(&cwd, "good.txt", b"fine");
    let missing = cwd.join("gone.txt");

    let reply = h
        .send(
            &id,
            "hello",
            vec![path_attachment(&good), path_attachment(&missing)],
            Caller::Local,
        )
        .await;
    let Reply::Error { message } = reply else {
        panic!("expected an error");
    };
    assert!(message.contains("gone.txt"), "{message}");
    let session = h.core.session(&id).unwrap();
    assert!(
        session
            .main_agent()
            .unwrap()
            .history
            .lock()
            .unwrap()
            .messages
            .is_empty()
    );
    assert!(
        !session.path_attached(&good),
        "nothing is allowed by a refused message"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn too_many_files_in_one_message_is_refused() {
    let h = harness().await;
    let (id, cwd) = h.session().await;
    let file = write(&cwd, "a.txt", b"a");
    let files = (0..=pled_harness_types::MAX_FILES_PER_MESSAGE)
        .map(|_| path_attachment(&file))
        .collect();
    let reply = h.send(&id, "x", files, Caller::Local).await;
    assert!(matches!(reply, Reply::Error { .. }), "{reply:?}");
}

/// One piece (`offset..end`) of `bytes` sent through `scope`, as a client does.
async fn piece(
    h: &Harness,
    scope: &Arc<UploadScope>,
    name: &str,
    bytes: &[u8],
    (offset, end): (usize, usize),
    upload: Option<String>,
) -> Reply {
    h.core
        .handle_upload(
            scope,
            Request::UploadChunk {
                sha256: hash_hex(bytes),
                name: name.into(),
                size: bytes.len() as u64,
                offset: offset as u64,
                upload,
                data: base64_of(&bytes[offset..end]),
            },
        )
        .await
}

/// Uploads `bytes` as `name` through `scope` the way a client does (every piece carries the
/// id the host named the upload with); the hash it ends up under.
async fn upload_through(h: &Harness, scope: &Arc<UploadScope>, name: &str, bytes: &[u8]) -> String {
    let mut offset = 0;
    let mut id = None;
    loop {
        let end = (offset + UPLOAD_CHUNK_BYTES).min(bytes.len());
        let reply = piece(h, scope, name, bytes, (offset, end), id.clone()).await;
        let Reply::Upload(progress) = reply else {
            panic!("upload reply, got {reply:?}");
        };
        if progress.done {
            return hash_hex(bytes);
        }
        id = progress.upload;
        offset = end;
    }
}

/// [`upload_through`] on a connection of its own.
async fn upload(h: &Harness, name: &str, bytes: &[u8]) -> String {
    upload_through(h, &h.core.upload_scope("device-1"), name, bytes).await
}

fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_device_attaches_its_upload_and_never_a_path() {
    let h = harness().await;
    let (id, cwd) = h.session().await;
    let local = write(&cwd, "mine.txt", b"x");

    // A path on the device's own computer means nothing here.
    let reply = h
        .send(&id, "hi", vec![path_attachment(&local)], Caller::Remote)
        .await;
    let Reply::Error { message } = reply else {
        panic!("a remote path must be refused");
    };
    assert!(message.contains("uploading"), "{message}");

    // Several chunks, so the whole path of a big file is exercised.
    let bytes: Vec<u8> = (0..(UPLOAD_CHUNK_BYTES * 2 + 17) as u32)
        .map(|i| (i % 251) as u8)
        .collect();
    let hash = upload(&h, "../../quarterly report.xlsx", &bytes).await;
    let reply = h
        .send(
            &id,
            "sum it up",
            vec![FileAttachment::Upload {
                hash: hash.clone(),
                name: "quarterly report.xlsx".into(),
            }],
            Caller::Remote,
        )
        .await;
    assert_eq!(reply, Reply::Ok);

    let message = h.first_user_message(&id);
    let file = &message.meta.files[0];
    // Stored under a shell-safe name; the name the user sees is the one that was sent.
    let stored = h
        .paths
        .uploads_dir()
        .join(&hash)
        .join("quarterly_report.xlsx");
    assert_eq!(
        file.path,
        stored.canonicalize().unwrap().to_string_lossy(),
        "the reference names the stored copy"
    );
    assert_eq!(file.name, "quarterly report.xlsx");
    assert_eq!(file.kind, FileKind::Xlsx);
    assert_eq!(file.size, bytes.len() as u64);
    assert_eq!(
        std::fs::read(&stored).unwrap(),
        bytes,
        "the reference points at the copy"
    );
    assert!(message.text().contains("type=\"xlsx\""));
    assert!(h.core.session(&id).unwrap().path_attached(&stored));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_that_is_not_there_or_does_not_match_is_refused() {
    let h = harness().await;
    let (id, _cwd) = h.session().await;

    let reply = h
        .send(
            &id,
            "hi",
            vec![FileAttachment::Upload {
                hash: hash_hex(b"never sent"),
                name: "ghost.pdf".into(),
            }],
            Caller::Remote,
        )
        .await;
    let Reply::Error { message } = reply else {
        panic!("a missing upload must be refused");
    };
    assert!(message.contains("attach it again"), "{message}");

    let scope = h.core.upload_scope("device-1");
    let lie = h
        .core
        .handle_upload(
            &scope,
            Request::UploadChunk {
                sha256: hash_hex(b"promised"),
                name: "x.bin".into(),
                size: 4,
                offset: 0,
                upload: None,
                data: base64_of(b"nope"),
            },
        )
        .await;
    let Reply::Error { message } = lie else {
        panic!("a wrong hash must be refused");
    };
    assert!(message.contains("hashes to"), "{message}");

    let too_big = h
        .core
        .handle_upload(
            &scope,
            Request::UploadChunk {
                sha256: hash_hex(b"x"),
                name: "big.bin".into(),
                size: pled_harness_types::MAX_UPLOAD_BYTES + 1,
                offset: 0,
                upload: None,
                data: base64_of(b"x"),
            },
        )
        .await;
    assert!(matches!(too_big, Reply::Error { .. }));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_does_not_go_through_the_global_handler() {
    let h = harness().await;
    let reply = h
        .core
        .handle_global(&Request::UploadChunk {
            sha256: hash_hex(b"x"),
            name: "x.bin".into(),
            size: 1,
            offset: 0,
            upload: None,
            data: base64_of(b"x"),
        })
        .await;
    let Some(Reply::Error { message }) = reply else {
        panic!("a piece without its connection must be refused, got {reply:?}");
    };
    assert!(message.contains("connection"), "{message}");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_windows_sending_the_same_file_both_complete() {
    let h = harness().await;
    let (a, b) = (
        h.core.upload_scope("window-a"),
        h.core.upload_scope("window-b"),
    );
    let bytes: Vec<u8> = (0..(UPLOAD_CHUNK_BYTES * 2 + 5) as u32)
        .map(|i| (i % 241) as u8)
        .collect();
    let (first_a, first_b) = (
        piece(&h, &a, "same.bin", &bytes, (0, UPLOAD_CHUNK_BYTES), None).await,
        piece(&h, &b, "same.bin", &bytes, (0, UPLOAD_CHUNK_BYTES), None).await,
    );
    let (Reply::Upload(first_a), Reply::Upload(first_b)) = (first_a, first_b) else {
        panic!("both windows get an upload id");
    };
    let (id_a, id_b) = (first_a.upload.unwrap(), first_b.upload.unwrap());
    assert_ne!(id_a, id_b);
    // The windows alternate: neither start truncates the other's partial.
    let mid = (UPLOAD_CHUNK_BYTES, 2 * UPLOAD_CHUNK_BYTES);
    let end = (2 * UPLOAD_CHUNK_BYTES, bytes.len());
    for (scope, id) in [(&a, &id_a), (&b, &id_b)] {
        let reply = piece(&h, scope, "same.bin", &bytes, mid, Some(id.clone())).await;
        assert!(
            matches!(reply, Reply::Upload(ref p) if !p.done),
            "{reply:?}"
        );
    }
    for (scope, id) in [(&b, &id_b), (&a, &id_a)] {
        let reply = piece(&h, scope, "same.bin", &bytes, end, Some(id.clone())).await;
        assert!(matches!(reply, Reply::Upload(ref p) if p.done), "{reply:?}");
    }
    let stored = h
        .paths
        .uploads_dir()
        .join(hash_hex(&bytes))
        .join("same.bin");
    assert_eq!(std::fs::read(stored).unwrap(), bytes);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_cannot_hold_every_upload_slot_and_leaves_none_behind() {
    let h = harness().await;
    let hostage = h.core.upload_scope("device-evil");
    let started = |n: u8| {
        let bytes = vec![n; 20];
        (hash_hex(&bytes), bytes)
    };
    for n in 0..pled_harness_types::MAX_UPLOADS_PER_OWNER as u8 {
        let (_, bytes) = started(n);
        let reply = piece(&h, &hostage, "p", &bytes, (0, 5), None).await;
        assert!(matches!(reply, Reply::Upload(_)), "{reply:?}");
    }
    let (_, bytes) = started(200);
    let refused = piece(&h, &hostage, "p", &bytes, (0, 5), None).await;
    let Reply::Error { message } = refused else {
        panic!("the device is over its quota");
    };
    assert!(message.contains("already has"), "{message}");

    // Another device is not affected.
    let other = h.core.upload_scope("device-fine");
    let reply = piece(&h, &other, "p", &bytes, (0, 5), None).await;
    assert!(matches!(reply, Reply::Upload(_)), "{reply:?}");

    // The connection ends: its half-sent files go with it.
    drop(hostage);
    let partials = h.paths.uploads_dir().join(".partial");
    let left = std::fs::read_dir(&partials).unwrap().count();
    assert_eq!(left, 1, "only the other device's upload is left");
}
