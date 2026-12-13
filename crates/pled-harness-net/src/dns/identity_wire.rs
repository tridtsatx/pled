//! CHAOS-class TXT identity queries (RFC 4892) over plain UDP.
//!
//! A resolver that answers `id.server` / `hostname.bind` names itself (an
//! anycast node, a PoP). Interceptors either answer with their own name or do
//! not support the query, so the answer is compared with what the provider
//! documents ([`super::intercept`]). Hickory's resolver only speaks the
//! Internet class, hence the few lines of wire format here.
//!
//! Bounded: two datagrams out, at most [`MAX_DATAGRAM`] bytes read per answer,
//! [`IDENTITY_TIMEOUT`] for the whole probe, no retries, no timers.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::net::SocketAddr;
use std::time::Duration;

use tokio::net::UdpSocket;

/// Both identity queries of one candidate must finish within this.
pub(crate) const IDENTITY_TIMEOUT: Duration = Duration::from_secs(2);
/// The names an identity is asked for, in the order they are preferred.
const IDENTITY_NAMES: [&str; 2] = ["id.server", "hostname.bind"];
const MAX_DATAGRAM: usize = 1232;
/// Longest identity text kept.
const MAX_IDENTITY_CHARS: usize = 64;
const TYPE_TXT: u16 = 16;
const CLASS_CH: u16 = 3;

/// What a plain resolver said about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Identity {
    /// A TXT identity (already trimmed and bounded).
    Text(String),
    /// It answered but names nothing (NXDOMAIN, REFUSED, SERVFAIL, empty).
    Unsupported,
    /// No usable answer at all (timeout, unreachable, garbage).
    NoAnswer,
}

/// Ask `server` for its identity under both names; the first text wins.
pub(crate) async fn probe_identity(server: SocketAddr) -> Identity {
    let ask = |name: &'static str| query(server, name);
    let both = futures::future::join(ask(IDENTITY_NAMES[0]), ask(IDENTITY_NAMES[1]));
    let Ok((first, second)) = tokio::time::timeout(IDENTITY_TIMEOUT, both).await else {
        return Identity::NoAnswer;
    };
    let answers = [first, second];
    if let Some(text) = answers.iter().find_map(|a| match a {
        Ok(Answer::Text(text)) => Some(text.clone()),
        Ok(Answer::Empty) | Err(()) => None,
    }) {
        return Identity::Text(text);
    }
    if answers.iter().any(|a| matches!(a, Ok(Answer::Empty))) {
        Identity::Unsupported
    } else {
        Identity::NoAnswer
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Text(String),
    Empty,
}

async fn query(server: SocketAddr, name: &str) -> Result<Answer, ()> {
    let bind: SocketAddr = if server.is_ipv4() {
        ([0, 0, 0, 0], 0).into()
    } else {
        ([0u16; 8], 0).into()
    };
    let socket = UdpSocket::bind(bind).await.map_err(|_| ())?;
    // Connected: datagrams from any other address are dropped by the kernel.
    socket.connect(server).await.map_err(|_| ())?;
    let id = random_id();
    socket.send(&build_query(id, name)).await.map_err(|_| ())?;
    let mut buf = [0u8; MAX_DATAGRAM];
    loop {
        let len = socket.recv(&mut buf).await.map_err(|_| ())?;
        // Not ours (wrong id / not a response): keep waiting for the timeout.
        if let Some(answer) = parse_response(&buf[..len], id) {
            return Ok(answer);
        }
    }
}

fn random_id() -> u16 {
    // `RandomState` is seeded from the OS per instance.
    (RandomState::new().build_hasher().finish() & 0xffff) as u16
}

/// A `TXT` / `CH` question for `name` (recursion not desired).
pub(crate) fn build_query(id: u16, name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(32);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes()); // flags: standard query
    out.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT
    out.extend_from_slice(&[0; 6]); // AN / NS / AR
    for label in name.split('.').filter(|l| !l.is_empty()) {
        // Names here are short constants; clamp anyway (a label is <= 63 bytes).
        let bytes = &label.as_bytes()[..label.len().min(63)];
        out.push(bytes.len() as u8);
        out.extend_from_slice(bytes);
    }
    out.push(0);
    out.extend_from_slice(&TYPE_TXT.to_be_bytes());
    out.extend_from_slice(&CLASS_CH.to_be_bytes());
    out
}

/// The TXT text of a response to `id`; `Empty` for an answer without TXT data
/// or with an error code; `None` when the datagram is not a response to `id`.
pub(crate) fn parse_response(data: &[u8], id: u16) -> Option<Answer> {
    if data.len() < 12 || data[..2] != id.to_be_bytes() || data[2] & 0x80 == 0 {
        return None;
    }
    let rcode = data[3] & 0x0f;
    let questions = u16::from_be_bytes([data[4], data[5]]);
    let answers = u16::from_be_bytes([data[6], data[7]]);
    if rcode != 0 || answers == 0 {
        return Some(Answer::Empty);
    }
    let mut at = 12;
    for _ in 0..questions {
        at = skip_name(data, at)?.checked_add(4)?;
    }
    for _ in 0..answers {
        at = skip_name(data, at)?;
        let header = data.get(at..at.checked_add(10)?)?;
        let record_type = u16::from_be_bytes([header[0], header[1]]);
        let rdlength = usize::from(u16::from_be_bytes([header[8], header[9]]));
        at += 10;
        let rdata = data.get(at..at.checked_add(rdlength)?)?;
        at += rdlength;
        if record_type == TYPE_TXT
            && let Some(text) = txt_text(rdata)
        {
            return Some(Answer::Text(text));
        }
    }
    Some(Answer::Empty)
}

/// Offset just past the (possibly compressed) name at `at`.
fn skip_name(data: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let len = *data.get(at)?;
        match len {
            0 => return at.checked_add(1),
            // A compression pointer ends the name.
            l if l & 0xc0 == 0xc0 => return at.checked_add(2),
            l if l & 0xc0 != 0 => return None,
            l => at = at.checked_add(1 + usize::from(l))?,
        }
    }
}

/// The character-strings of a TXT record joined, printable ASCII only, bounded.
fn txt_text(rdata: &[u8]) -> Option<String> {
    let mut text = String::new();
    let mut at = 0;
    while at < rdata.len() {
        let len = usize::from(rdata[at]);
        let chunk = rdata.get(at + 1..at + 1 + len)?;
        text.extend(
            chunk
                .iter()
                .map(|b| char::from(*b))
                .filter(|c| !c.is_control()),
        );
        at += 1 + len;
    }
    let text: String = text.trim().chars().take(MAX_IDENTITY_CHARS).collect();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
#[path = "identity_wire_tests.rs"]
mod identity_wire_tests;
