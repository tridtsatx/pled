//! Files a message attaches: the model gets one reference line per file (never the content),
//! the user's read-only tools may read them unasked, the allowlist survives a resume, and a
//! paired device sends its files as uploads.

// Windows: this test binary is also the `pled shell-worker` its tasks run in.
#[cfg(windows)]
#[path = "../src/test_worker.rs"]
mod test_worker;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pled_harness_config::Paths;
use pled_harness_core::core::{Core, CoreDeps};
use pled_harness_core::path_read::Caller;
use pled_harness_exec::TaskManager;
use pled_harness_image::store::hash_hex;
use pled_harness_mcp::McpPool;
use pled_harness_provider::ProviderRegistry;
use pled_harness_provider::mock::{MockProvider, MockResponse};
use pled_harness_store::Store;
use pled_harness_tools::ToolRegistry;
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
        self.mock.push(MockResponse::Text("noted".into()));
        let mut rx = self.core.subscribe(id).unwrap();
        let reply = self
            .core
            .handle_from(
                id,
                Request::UserMessage {
                    text: text.into(),
                    images: Vec::new(),
                    message_id: None,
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
        lines[1].contains(&format!("path=\"{}\"", pdf.display())),
        "outside the cwd, as given"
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
async fn an_attached_path_is_allowed_below_a_folder_only_and_survives_a_resume() {
    let h = harness().await;
    let (id, cwd) = h.session().await;
    let outside = h.tmp.path().join("elsewhere");
    let attached_file = write(&outside, ".env", b"TOKEN=1");
    let sibling = write(&outside, ".env.local", b"TOKEN=2");
    let folder = outside.join("inbox");
    let inside = write(&folder.join("deep"), "x.txt", b"x");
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
        assert!(session.path_attached(&inside));
        assert!(session.path_attached(&folder));
        assert!(
            !session.path_attached(&sibling),
            "a sibling file is not attached"
        );
        assert!(
            !session.path_attached(&beside),
            "`inbox2` is not inside `inbox`"
        );
        assert!(!session.path_attached(&outside));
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

/// Uploads `bytes` as `name` the way a client does; the hash it ends up under.
async fn upload(h: &Harness, name: &str, bytes: &[u8]) -> String {
    let hash = hash_hex(bytes);
    let mut offset = 0;
    loop {
        let end = (offset + UPLOAD_CHUNK_BYTES).min(bytes.len());
        let reply = h
            .core
            .handle_global(&Request::UploadChunk {
                sha256: hash.clone(),
                name: name.into(),
                size: bytes.len() as u64,
                offset: offset as u64,
                data: base64_of(&bytes[offset..end]),
            })
            .await
            .expect("a global request");
        let Reply::Upload(progress) = reply else {
            panic!("upload reply, got {reply:?}");
        };
        if progress.done {
            return hash;
        }
        offset = end;
    }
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
    let stored = h
        .paths
        .uploads_dir()
        .join(&hash)
        .join("quarterly report.xlsx");
    assert_eq!(file.path, stored.to_string_lossy());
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

    let lie = h
        .core
        .handle_global(&Request::UploadChunk {
            sha256: hash_hex(b"promised"),
            name: "x.bin".into(),
            size: 4,
            offset: 0,
            data: base64_of(b"nope"),
        })
        .await
        .expect("global");
    let Reply::Error { message } = lie else {
        panic!("a wrong hash must be refused");
    };
    assert!(message.contains("hashes to"), "{message}");

    let too_big = h
        .core
        .handle_global(&Request::UploadChunk {
            sha256: hash_hex(b"x"),
            name: "big.bin".into(),
            size: pled_harness_types::MAX_UPLOAD_BYTES + 1,
            offset: 0,
            data: base64_of(b"x"),
        })
        .await
        .expect("global");
    assert!(matches!(too_big, Reply::Error { .. }));
}
