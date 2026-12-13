use pled_harness_client::ClientEventContext;

use super::*;

fn disconnected(reason: &str) -> ClientEvent {
    ClientEvent::Disconnected {
        context: ClientEventContext::unscoped(),
        reason: reason.to_owned(),
    }
}

fn reconnecting(attempt: u32) -> ClientEvent {
    ClientEvent::Reconnecting {
        context: ClientEventContext::unscoped(),
        attempt,
    }
}

fn connected() -> ClientEvent {
    ClientEvent::Connected {
        context: ClientEventContext::unscoped(),
        daemon_version: "1".into(),
        pid: 1,
        version_change: None,
    }
}

#[test]
fn a_drop_and_the_retries_keep_the_reason_until_the_link_is_back() {
    let mut conn = Conn::Connected;
    conn.on_client(&disconnected("the relay closed the connection"));
    assert_eq!(
        conn,
        Conn::Offline {
            reason: "the relay closed the connection".into()
        }
    );
    conn.on_client(&reconnecting(1));
    conn.on_client(&reconnecting(2));
    assert_eq!(
        conn,
        Conn::Reconnecting {
            attempt: 2,
            reason: "the relay closed the connection".into()
        }
    );
    assert!(conn.is_pending());
    conn.on_client(&connected());
    assert_eq!(conn, Conn::Connected);
    assert!(!conn.is_pending());
}

#[test]
fn a_refusal_that_ends_the_client_is_what_the_screen_shows() {
    let mut conn = Conn::Reconnecting {
        attempt: 3,
        reason: "the relay closed the connection".into(),
    };
    conn.on_client(&disconnected(
        "the host refused the session: unknown device",
    ));
    conn.ended();
    assert_eq!(
        conn.failure(),
        Some("the host refused the session: unknown device")
    );
    assert!(!conn.is_pending());
}

#[test]
fn an_end_with_no_reason_says_the_connection_closed() {
    for mut conn in [
        Conn::Connected,
        Conn::Connecting,
        Conn::Offline {
            reason: String::new(),
        },
    ] {
        conn.ended();
        assert_eq!(conn.failure(), Some("The connection closed."));
    }
}

#[test]
fn session_traffic_leaves_the_link_alone() {
    let mut conn = Conn::Failed("no".into());
    conn.on_client(&ClientEvent::ResyncNeeded {
        context: ClientEventContext::unscoped(),
    });
    assert_eq!(conn, Conn::Failed("no".into()));
}
