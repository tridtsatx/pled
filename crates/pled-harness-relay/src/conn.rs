//! One WebSocket connection: forwards between its socket and the hub, enforces the frame cap,
//! the rate limit and the idle timeout, and drives the keepalive (the relay pings, so clients
//! need no timers of their own at rest).

use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use futures::{Sink, SinkExt, StreamExt};
use tokio::time::{Instant, MissedTickBehavior, interval_at, timeout};
use tokio_util::sync::CancellationToken;

use crate::config::{Config, MAX_PAYLOAD};
use crate::hub::{Delivery, Joined, Membership, Outbound, Role, close, close_message};
use crate::limit::ConnLimiter;
use crate::wire::{self, DATA_HEADER};

/// How long a closing connection may take to flush its close frame and read the peer's reply.
const CLOSE_GRACE: Duration = Duration::from_secs(2);

pub async fn run(socket: WebSocket, joined: Joined, shutdown: CancellationToken, cfg: Arc<Config>) {
    let Joined {
        member,
        mut ctrl_rx,
        mut inbox,
        kill,
    } = joined;
    let (mut sink, mut stream) = socket.split();
    let mut limiter = ConnLimiter::new(&cfg, std::time::Instant::now());
    let mut last_seen = Instant::now();
    let mut ping = interval_at(Instant::now() + cfg.ping_interval, cfg.ping_interval);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let stall = cfg.idle_timeout;

    // The reason a connection ends is a close frame we still try to deliver.
    let ending: Option<Message> = loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => break Some(close_message(close::GOING_AWAY, "relay shutting down")),
            () = kill.cancelled() => break Some(close_message(close::POLICY, "too slow")),
            ctrl = ctrl_rx.recv() => match ctrl {
                Some(msg @ Message::Close(_)) => {
                    // Flush already-queued data frames (e.g. a host refusal/close notice)
                    // before closing the socket.
                    while let Ok(Outbound { msg: data, permit }) = inbox.try_recv() {
                        let result = send(&mut sink, data, CLOSE_GRACE).await;
                        drop(permit);
                        if result.is_err() {
                            break;
                        }
                    }
                    break Some(msg);
                }
                Some(msg) => {
                    if send(&mut sink, msg, stall).await.is_err() {
                        break None;
                    }
                }
                None => break None,
            },
            out = inbox.recv() => match out {
                Some(Outbound { msg, permit }) => {
                    let result = send(&mut sink, msg, stall).await;
                    drop(permit);
                    if result.is_err() {
                        break None;
                    }
                }
                None => break None,
            },
            _ = ping.tick() => {
                if last_seen.elapsed() >= cfg.idle_timeout {
                    break Some(close_message(close::GOING_AWAY, "idle"));
                }
                if send(&mut sink, Message::Ping(Default::default()), stall).await.is_err() {
                    break None;
                }
            }
            msg = stream.next() => {
                let Some(Ok(msg)) = msg else { break None };
                last_seen = Instant::now();
                match handle(&member, msg, &cfg, &mut limiter) {
                    Ok(Some(delivery)) => {
                        // Waits for room in the receiver's queue; this socket is not read
                        // meanwhile, which is how a fast sender is slowed down.
                        tokio::select! {
                            () = delivery.deliver(cfg.stall_timeout) => {}
                            () = shutdown.cancelled() => {}
                            () = kill.cancelled() => {}
                        }
                    }
                    Ok(None) => {}
                    Err(end) => break end,
                }
            }
        }
    };
    // The seat is free as soon as the connection is over, even while the close handshake runs.
    drop(member);
    if let Some(msg) = ending
        && send(&mut sink, msg, CLOSE_GRACE).await.is_ok()
    {
        // Let the peer read the close frame and answer it: dropping the socket first can reset
        // the connection and discard the frame before the peer has read it.
        let _ = timeout(CLOSE_GRACE, async {
            while let Some(Ok(m)) = stream.next().await {
                if matches!(m, Message::Close(_)) {
                    break;
                }
            }
        })
        .await;
    }
}

/// A write that cannot finish within `limit` means the peer stopped reading.
async fn send<S>(sink: &mut S, msg: Message, limit: Duration) -> Result<(), ()>
where
    S: Sink<Message> + Unpin,
{
    timeout(limit, sink.send(msg))
        .await
        .map_err(|_| ())?
        .map_err(|_| ())
}

/// Routes one inbound message. `Err(Some(close))` ends the connection with that frame,
/// `Err(None)` ends it silently.
fn handle(
    member: &Membership,
    msg: Message,
    cfg: &Config,
    limiter: &mut ConnLimiter,
) -> Result<Option<Delivery>, Option<Message>> {
    let len = match &msg {
        Message::Binary(b) => {
            #[cfg(feature = "testing")]
            if let Some(probe) = &cfg.probe {
                probe.frame(b);
            }
            b.len()
        }
        Message::Text(t) => t.len(),
        Message::Ping(b) | Message::Pong(b) => b.len(),
        Message::Close(_) => return Err(None),
    };
    if !limiter.allow(len, std::time::Instant::now()) {
        return Err(Some(close_message(close::POLICY, "rate limit")));
    }
    let max_frame = cfg.max_frame.min(MAX_PAYLOAD);
    let mut delivery = None;
    match msg {
        Message::Binary(frame) => match member.role() {
            Role::Device => {
                if frame.len() > max_frame {
                    return Err(Some(close_message(close::TOO_BIG, "frame too large")));
                }
                delivery = member.forward_device(&frame);
            }
            Role::Host => {
                if frame.len() > max_frame + DATA_HEADER {
                    return Err(Some(close_message(close::TOO_BIG, "frame too large")));
                }
                match wire::parse_host_frame(&frame) {
                    Ok(f) => delivery = member.forward_host(f),
                    Err(_) => return Err(Some(close_message(close::PROTOCOL, "bad host frame"))),
                }
            }
        },
        Message::Text(_) => {
            return Err(Some(close_message(
                close::UNSUPPORTED,
                "binary frames only",
            )));
        }
        // tungstenite answers pings itself; both only count as activity.
        Message::Ping(_) | Message::Pong(_) => {}
        Message::Close(_) => return Err(None),
    }
    Ok(delivery)
}
