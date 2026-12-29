//! The daemon reads behind file links: `StatPaths` for the paths the transcript names (file
//! cards, clickable paths) and `ReadPath` for the rail's file viewer. Both go through the
//! daemon, local or remote, so one set of rules decides what is served (`pled-harness-core`'s
//! `path_read`).

use gpui::Context;
use pled_harness_client::ClientError;
use pled_harness_i18n::t;
use pled_harness_types::{Reply, Request};

use super::file_viewer::{FileViewMode, FileViewer};
use super::hooks::{GuiBg, GuiBgResponse};
use super::pager::PageNav;
use super::{AppModel, AppUpdate};

impl AppModel {
    /// Asks the daemon about the paths among `paths` not asked yet this session.
    pub fn resolve_paths<'a>(&mut self, paths: impl IntoIterator<Item = &'a str>) {
        let (Some(client), Some(bridge)) = (self.client.clone(), &self.bridge) else {
            return;
        };
        let context = self.core.session_context();
        let client_context = client.event_context();
        for asked in self.path_stats.begin(paths) {
            let client = client.clone();
            let context = context.clone();
            let client_context = client_context.clone();
            let tx = self.bg_tx.clone();
            bridge.handle().spawn(async move {
                let result = client
                    .request_session_for(
                        client_context,
                        Request::StatPaths {
                            paths: asked.clone(),
                        },
                    )
                    .await;
                let _ = tx.send(GuiBg::Frontend(GuiBgResponse::PathStats {
                    context,
                    asked,
                    result,
                }));
            });
        }
    }

    /// Opens the file viewer on `path` (as the link named it) and reads its first page.
    pub fn open_file_viewer(&mut self, path: String, cx: &mut Context<Self>) {
        let mut viewer = FileViewer::new(path);
        let offset = viewer.open();
        self.file_viewer = Some(viewer);
        if let Some(offset) = offset {
            self.request_file_page(offset);
        }
        self.notify_rail(cx);
    }

    pub fn file_viewer_go(&mut self, nav: PageNav, cx: &mut Context<Self>) {
        let Some(offset) = self.file_viewer.as_mut().and_then(|viewer| viewer.go(nav)) else {
            return;
        };
        self.request_file_page(offset);
        self.notify_rail(cx);
    }

    pub fn file_viewer_reload(&mut self, cx: &mut Context<Self>) {
        let Some(offset) = self.file_viewer.as_mut().and_then(FileViewer::reload) else {
            return;
        };
        self.request_file_page(offset);
        self.notify_rail(cx);
    }

    pub fn file_viewer_set_mode(&mut self, mode: FileViewMode, cx: &mut Context<Self>) {
        let changed = self
            .file_viewer
            .as_mut()
            .is_some_and(|viewer| viewer.set_view_mode(mode));
        if changed {
            self.notify_rail(cx);
        }
    }

    pub fn close_file_viewer(&mut self, cx: &mut Context<Self>) {
        if self.file_viewer.take().is_some() {
            self.notify_rail(cx);
        }
    }

    fn notify_rail(&self, cx: &mut Context<Self>) {
        cx.emit(AppUpdate {
            panel: true,
            rail: true,
            ..AppUpdate::default()
        });
        cx.notify();
    }

    /// Fetch only the daemon's bytes. A missing client or a refusal leaves the lightbox empty.
    pub(crate) fn request_file_image(
        &self,
        path: String,
    ) -> Option<tokio::sync::oneshot::Receiver<String>> {
        let client = self.client.clone()?;
        let context = client.event_context();
        let (mut tx, rx) = tokio::sync::oneshot::channel();
        self.rt_handle.spawn(async move {
            let request = Request::ReadPath {
                path: path.clone(),
                offset: 0,
                max_bytes: 0,
                image: true,
            };
            // Closing the lightbox must release the client's session gate without waiting for IO.
            let reply = tokio::select! {
                _ = tx.closed() => return,
                result = client.request_session_for(context, request) => result,
            };
            if let Ok(Reply::PathPage(page)) = reply
                && page.asked == path
                && let Some(data) = page.image_base64
            {
                let _ = tx.send(data);
            }
        });
        Some(rx)
    }

    fn request_file_page(&mut self, offset: u64) {
        let Some(viewer) = self.file_viewer.as_mut() else {
            return;
        };
        let asked = viewer.asked.clone();
        let (Some(client), Some(bridge)) = (self.client.clone(), &self.bridge) else {
            viewer.fail(t!("shell-error-not-connected-daemon"));
            return;
        };
        let context = self.core.session_context();
        let client_context = client.event_context();
        let tx = self.bg_tx.clone();
        bridge.handle().spawn(async move {
            let result = client
                .request_session_for(
                    client_context,
                    Request::ReadPath {
                        path: asked.clone(),
                        offset,
                        max_bytes: 0,
                        image: false,
                    },
                )
                .await;
            let _ = tx.send(GuiBg::Frontend(GuiBgResponse::PathPage {
                context,
                asked,
                result,
            }));
        });
    }

    /// Folds a `StatPaths` answer; the transcript redraws its links and cards.
    pub(super) fn fold_path_stats(
        &mut self,
        asked: Vec<String>,
        result: Result<Reply, ClientError>,
        update: &mut AppUpdate,
    ) {
        match result {
            Ok(Reply::PathStats { stats }) => self.path_stats.land(asked, stats),
            Ok(_) | Err(_) => self.path_stats.fail(asked),
        }
        update.transcript = true;
    }

    /// Folds a `ReadPath` answer into the open viewer (a viewer on another path drops it).
    pub(super) fn fold_path_page(
        &mut self,
        asked: &str,
        result: Result<Reply, ClientError>,
        update: &mut AppUpdate,
    ) {
        let Some(viewer) = self
            .file_viewer
            .as_mut()
            .filter(|viewer| viewer.asked == asked)
        else {
            return;
        };
        match result {
            Ok(Reply::PathPage(page)) => {
                viewer.apply(*page);
            }
            Ok(Reply::Error { message }) => viewer.fail(message),
            Ok(_) => viewer.fail(t!("shell-error-unexpected-reply")),
            Err(error) => viewer.fail(error.to_string()),
        }
        update.panel = true;
        update.rail = true;
    }
}
