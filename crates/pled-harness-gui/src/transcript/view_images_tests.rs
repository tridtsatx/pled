use std::time::Duration;

use base64::prelude::*;
use gpui::TestAppContext;
use pled_harness_client::{Client, Connector};
use pled_harness_config::Paths;
use pled_harness_types::{
    Attach, Config, Envelope, ModelRoute, PROTOCOL_VERSION, PathKind, PathPage, Reply, Request,
    ServerMessage, SessionId, SessionMeta, SessionSnapshot,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

use super::*;
use crate::app::theme_mode_for_config;
use crate::embed::EmbedOptions;
use crate::remote::RemoteHost;
use crate::theme::Theme;

async fn receive(peer: &mut BufReader<DuplexStream>) -> Envelope {
    let mut line = String::new();
    tokio::time::timeout(Duration::from_secs(3), peer.read_line(&mut line))
        .await
        .expect("client sent a request")
        .expect("read");
    serde_json::from_str(&line).expect("envelope")
}

async fn answer(peer: &mut BufReader<DuplexStream>, reply: Reply) -> Request {
    let Envelope { id, req } = receive(peer).await;
    let mut line = serde_json::to_vec(&ServerMessage::Reply { id, reply }).expect("encode");
    line.push(b'\n');
    peer.write_all(&line).await.expect("reply");
    req
}

async fn attach(client: &Client, peer: &mut BufReader<DuplexStream>, session: &str) {
    let session = SessionId::new(session);
    let snapshot = SessionSnapshot {
        meta: SessionMeta::new(
            session.clone(),
            "/project".into(),
            ModelRoute::new("test", "model"),
        ),
        agents: vec![],
        next_agent: None,
        plan: Default::default(),
        tasks: vec![],
        usage: Default::default(),
        transcript: vec![],
        has_more_history: false,
        pending_permissions: vec![],
        pending_questions: vec![],
        turn_active: false,
        active_turn: None,
        terminal_turn: None,
        terminal_error: None,
        cron_jobs: vec![],
        monitors: vec![],
        instructions: Default::default(),
        seq: 0,
    };
    let (result, _) = tokio::join!(
        client.attach(Attach::Resume { session }),
        answer(peer, Reply::Attached(snapshot))
    );
    result.expect("attach");
}

#[gpui::test]
fn remote_files_deliver_the_hosts_pixels_and_cancel_a_closed_read(cx: &mut TestAppContext) {
    let scratch = tempfile::tempdir().expect("scratch");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let paths = Paths::under(scratch.path());
    let config = Config::default();
    cx.update(|cx| Theme::init(theme_mode_for_config(&config), cx));
    let mut opts = EmbedOptions::new(
        paths.clone(),
        rt.handle().clone(),
        scratch.path().to_owned(),
    )
    .into_gui_options(config);
    opts.remote = Some(RemoteHost::new(&paths, "test").expect("host"));
    let (stream, other) = tokio::io::duplex(8192);
    let mut peer = BufReader::new(other);
    let connector = Connector::new(|| async {
        Err::<DuplexStream, _>(std::io::ErrorKind::NotConnected.into())
    });
    let (client, _events) = rt.block_on(async {
        let hello = Reply::Hello {
            daemon_version: "test".into(),
            protocol: PROTOCOL_VERSION,
            pid: 1,
            host_name: None,
        };
        let (connected, _) = tokio::join!(
            Client::connect_stream(stream, connector, opts.client.clone()),
            answer(&mut peer, hello)
        );
        connected.expect("connect")
    });
    let client = Arc::new(client);
    rt.block_on(attach(&client, &mut peer, "first"));
    let app = cx.update(|cx| {
        cx.new(|_| {
            let mut app = AppModel::from_options(opts, rt.handle().clone());
            app.client = Some(client.clone());
            app
        })
    });
    let view = cx.add_window(|_, cx| TranscriptView::new(cx));
    let open = |cx: &mut TestAppContext| {
        view.update(cx, |view, window, cx| {
            view.open_file_image("same.png".into(), &app, window, cx)
        })
        .expect("open");
        cx.run_until_parked();
    };
    open(cx);
    let pending = rt.block_on(receive(&mut peer));
    assert!(matches!(pending.req, Request::ReadPath { image: true, .. }));
    view.update(cx, |view, window, cx| view.close_lightbox(window, cx))
        .expect("close");
    cx.run_until_parked();
    // An unanswered read must not hold the session gate across a switch.
    rt.block_on(attach(&client, &mut peer, "second"));
    open(cx);
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("png");
    let mut png = png.into_inner();
    png.resize(1024 * 1024, 0);
    let page = PathPage {
        asked: "same.png".into(),
        path: "/project/same.png".into(),
        kind: PathKind::File,
        offset: 0,
        next: None,
        total_bytes: png.len() as u64,
        text: String::new(),
        binary: true,
        image_base64: Some(BASE64_STANDARD.encode(png)),
        entries: vec![],
        more_entries: false,
    };
    rt.block_on(async {
        let request = answer(&mut peer, Reply::PathPage(Box::new(page))).await;
        assert!(matches!(request, Request::ReadPath {path, image: true, ..} if path == "same.png"));
        // The exclusive session gate ensures the reply landed before driving GPUI.
        let (closed, _) = tokio::join!(client.close_session(), answer(&mut peer, Reply::Ok));
        closed.expect("close session");
    });
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        let pixels = view
            .lightbox
            .as_ref()
            .and_then(|image| image.texture.as_ref())
            .and_then(|texture| texture.as_bytes(0))
            .expect("host texture");
        assert_eq!(pixels, [3, 2, 1, 255]);
    })
    .expect("view");
}

#[gpui::test]
fn a_disconnected_remote_lightbox_never_loads_the_local_file(cx: &mut TestAppContext) {
    let scratch = tempfile::tempdir().expect("scratch");
    let file = scratch.path().join("same.png");
    image::RgbaImage::new(1, 1)
        .save(&file)
        .expect("local image");
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    let paths = Paths::under(scratch.path());
    let options = EmbedOptions::new(
        paths.clone(),
        rt.handle().clone(),
        scratch.path().to_owned(),
    );
    let config = Config::default();
    cx.update(|cx| Theme::init(theme_mode_for_config(&config), cx));
    let view = cx.add_window(|_, cx| TranscriptView::new(cx));
    for remote in [false, true] {
        let mut opts = options.clone().into_gui_options(config.clone());
        if remote {
            opts.remote = Some(RemoteHost::new(&paths, "test").expect("host"));
        }
        let app = cx.update(|cx| cx.new(|_| AppModel::from_options(opts, rt.handle().clone())));
        view.update(cx, |view, window, cx| {
            view.open_file_image(file.to_string_lossy().into_owned(), &app, window, cx);
        })
        .expect("open");
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let image = view.lightbox.as_ref().expect("lightbox");
            assert!(image.loading.is_none());
            assert_eq!(image.texture.is_some(), !remote);
        })
        .expect("view");
    }
}
