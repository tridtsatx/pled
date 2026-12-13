//! Connection lifetime notifications.

use super::*;
use std::time::Duration;

#[tokio::test]
async fn disconnect_notification_survives_wait_registration_gap() {
    let connections = Arc::new(std::sync::atomic::AtomicUsize::new(1));
    let disconnected = Arc::new(tokio::sync::Notify::new());
    let waiting = disconnected.notified();

    {
        let _guard = ConnectionGuard {
            connections: Arc::clone(&connections),
            disconnected: Arc::clone(&disconnected),
        };
    }

    assert_eq!(connections.load(Ordering::SeqCst), 0);
    assert!(
        tokio::time::timeout(Duration::from_secs(1), waiting)
            .await
            .is_ok()
    );
}
