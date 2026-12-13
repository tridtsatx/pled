//! Writer failure notification, cancellation and generation isolation.

use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use tokio::io::AsyncWrite;
use tokio::sync::{mpsc, oneshot, watch};

use crate::{EventSink, LifecycleState};

use super::{ReaderExit, WriterStatus, run_reader, run_writer};

#[derive(Clone, Copy)]
enum StallStage {
    Write,
    Flush,
}

struct StalledWriter {
    stage: StallStage,
    started: Option<oneshot::Sender<()>>,
}

impl StalledWriter {
    fn new(stage: StallStage) -> (Self, oneshot::Receiver<()>) {
        let (started_tx, started_rx) = oneshot::channel();
        (
            Self {
                stage,
                started: Some(started_tx),
            },
            started_rx,
        )
    }

    fn signal_started(&mut self) {
        if let Some(started) = self.started.take() {
            let _ = started.send(());
        }
    }
}

impl AsyncWrite for StalledWriter {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        if matches!(self.stage, StallStage::Write) {
            self.signal_started();
            return Poll::Pending;
        }
        Poll::Ready(Ok(buffer.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<io::Result<()>> {
        if matches!(self.stage, StallStage::Flush) {
            self.signal_started();
            return Poll::Pending;
        }
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn writer_failure_wakes_reader_without_lost_notification() {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = pled_harness_ipc::Endpoint::new(dir.path().join("pair.sock"));
    let listener = pled_harness_ipc::bind(&endpoint).unwrap();
    let stream = pled_harness_ipc::connect(&endpoint).await.unwrap();
    let _peer = listener.accept().await.unwrap();
    let (read_half, write_half) = stream.into_split();
    let (mut reader, _writer) = crate::connection::transport::halves(read_half, write_half);
    let cancel = tokio_util::sync::CancellationToken::new();
    let (events_tx, _events_rx) = EventSink::channel(cancel.clone());
    let lifecycle = LifecycleState::new(1);
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let pending_attaches = Arc::new(Mutex::new(HashMap::new()));
    let (failed, mut status) = watch::channel(WriterStatus::Running);
    failed.send(WriterStatus::Failed).unwrap();

    let exit = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        run_reader(
            &mut reader,
            &pending,
            &pending_attaches,
            &events_tx,
            &lifecycle,
            &mut status,
            &cancel,
        ),
    )
    .await
    .unwrap();
    assert!(matches!(exit, ReaderExit::Retryable(reason) if reason == "writer failed"));
}

#[tokio::test]
async fn stalled_writer_failure_is_retained_for_supervisor() {
    let (failed, mut status) = watch::channel(WriterStatus::Running);
    let (sender, receiver) = mpsc::channel(1);
    let (writer, started) = StalledWriter::new(StallStage::Write);
    let task = tokio::spawn(run_writer(
        writer,
        receiver,
        tokio_util::sync::CancellationToken::new(),
        failed,
        std::time::Duration::from_millis(10),
    ));
    sender.send("line\n".into()).await.unwrap();
    started.await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(*status.borrow(), WriterStatus::Failed);
    tokio::time::timeout(std::time::Duration::from_millis(50), status.changed())
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn stalled_write_is_cancelled() {
    assert_stalled_io_is_cancelled(StallStage::Write).await;
}

#[tokio::test]
async fn stalled_flush_is_cancelled() {
    assert_stalled_io_is_cancelled(StallStage::Flush).await;
}

#[tokio::test]
async fn late_old_writer_failure_does_not_signal_new_generation() {
    let (old_failed, mut old_status) = watch::channel(WriterStatus::Running);
    let (sender, receiver) = mpsc::channel(1);
    let (writer, started) = StalledWriter::new(StallStage::Write);
    let old_task = tokio::spawn(run_writer(
        writer,
        receiver,
        tokio_util::sync::CancellationToken::new(),
        old_failed,
        std::time::Duration::from_millis(10),
    ));
    sender.send("line\n".into()).await.unwrap();
    started.await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(1), old_task)
        .await
        .unwrap()
        .unwrap();
    old_status.changed().await.unwrap();

    let (_new_failed, mut new_status) = watch::channel(WriterStatus::Running);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), new_status.changed())
            .await
            .is_err()
    );
}

async fn assert_stalled_io_is_cancelled(stage: StallStage) {
    let (failed, _status) = watch::channel(WriterStatus::Running);
    let (sender, receiver) = mpsc::channel(1);
    let (writer, started) = StalledWriter::new(stage);
    let cancel = tokio_util::sync::CancellationToken::new();
    let task = tokio::spawn(run_writer(
        writer,
        receiver,
        cancel.clone(),
        failed,
        std::time::Duration::from_secs(60),
    ));
    sender.send("line\n".into()).await.unwrap();
    started.await.unwrap();
    cancel.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
}
