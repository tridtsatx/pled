use super::*;

fn runtime() -> tokio::runtime::Runtime {
    Builder::new_current_thread().enable_time().build().unwrap()
}

async fn settle() {
    for _ in 0..32 {
        tokio::task::yield_now().await;
    }
}

fn marker(msg: &BridgeMsg) -> String {
    match msg {
        BridgeMsg::ConnectFailed(text) => text.clone(),
        BridgeMsg::Connected { .. }
        | BridgeMsg::ClientEvent(_)
        | BridgeMsg::Bg(_)
        | BridgeMsg::ResyncDue => panic!("unexpected bridge message"),
    }
}

/// A paused GUI must not grow the bridge queue: the producer parks at the
/// bound (so the client's own coalescing queue absorbs the burst), and once the
/// pump resumes every message arrives, in order — nothing is dropped here.
#[test]
fn a_paused_consumer_parks_the_bridge_at_the_bound() {
    runtime().block_on(async {
        let (ui_tx, mut ui_rx) = mpsc::channel::<BridgeMsg>(UI_QUEUE_CAPACITY);
        let (_shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
        let total = UI_QUEUE_CAPACITY * 3;
        let producer = tokio::spawn(async move {
            for i in 0..total {
                let msg = BridgeMsg::ConnectFailed(i.to_string());
                if !forward(&ui_tx, msg, &mut shutdown_rx).await {
                    return false;
                }
            }
            true
        });

        settle().await;
        assert!(!producer.is_finished(), "the bridge waits for the GUI");
        assert_eq!(
            ui_rx.len(),
            UI_QUEUE_CAPACITY,
            "the queue holds at its bound"
        );

        let mut received = Vec::with_capacity(total);
        while received.len() < total {
            let msg = ui_rx.recv().await.unwrap();
            received.push(marker(&msg));
        }
        assert!(producer.await.unwrap());
        let expected: Vec<String> = (0..total).map(|i| i.to_string()).collect();
        assert_eq!(received, expected);
    });
}

/// Shutdown must not hang behind a full queue: the GPUI thread blocks on the
/// bridge finishing while it is no longer pumping.
#[test]
fn shutdown_wins_over_a_full_queue() {
    runtime().block_on(async {
        let (ui_tx, _ui_rx) = mpsc::channel::<BridgeMsg>(1);
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
        ui_tx.try_send(BridgeMsg::ResyncDue).ok().unwrap();
        let blocked =
            tokio::spawn(
                async move { forward(&ui_tx, BridgeMsg::ResyncDue, &mut shutdown_rx).await },
            );
        settle().await;
        assert!(!blocked.is_finished());
        shutdown_tx.send(()).unwrap();
        assert!(!blocked.await.unwrap(), "shutdown stops the bridge");
    });
}
