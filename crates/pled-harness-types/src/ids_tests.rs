use super::*;

#[test]
fn session_id_generate_format_and_uniqueness() {
    let a = SessionId::generate();
    let b = SessionId::generate();

    assert_ne!(a, b);

    let s = a.as_str();
    assert!(s.starts_with("pled-"), "expected pled- prefix, got {s}");
    assert_eq!(
        s.len(),
        18,
        "expected pled-xxxxxxxx-xxxx length 18, got {s}"
    );

    let parts: Vec<&str> = s["pled-".len()..].split('-').collect();
    assert_eq!(parts.len(), 2, "expected 2 parts after prefix, got {s}");
    assert_eq!(parts[0].len(), 8, "expected 8 hex chars, got {}", parts[0]);
    assert_eq!(parts[1].len(), 4, "expected 4 hex chars, got {}", parts[1]);

    assert!(
        parts[0]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
        "expected lowercase hex for part 0: {}",
        parts[0]
    );
    assert!(
        parts[1]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
        "expected lowercase hex for part 1: {}",
        parts[1]
    );
}

#[test]
fn other_generated_ids_have_prefix_and_are_unique() {
    let a = AgentId::generate();
    let b = AgentId::generate();
    assert!(a.as_str().starts_with("agt_"));
    assert_ne!(a, b);

    let t = TurnId::generate();
    assert!(t.as_str().starts_with("trn_"));

    let c = CallId::generate();
    assert!(c.as_str().starts_with("call_"));

    let task = TaskId::generate();
    assert!(task.as_str().starts_with("tsk_"));

    let p = PermissionId::generate();
    assert!(p.as_str().starts_with("perm_"));

    let cl = ClientId::generate();
    assert!(cl.as_str().starts_with("cli_"));
}

#[test]
fn generated_ids_keep_the_prefix_and_twelve_hex_shape() {
    let id = TaskId::generate();
    let s = id.as_str();
    assert_eq!(s.len(), "tsk_".len() + 12, "{s}");
    let payload = &s["tsk_".len()..];
    assert!(
        payload
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
        "expected lowercase hex payload: {payload}"
    );
    assert_eq!(TaskId::PREFIX, "tsk");
}

#[test]
fn a_process_starts_anywhere_in_the_48_bit_space() {
    // The first ids of two short-lived processes (two headless runs, two daemon starts)
    // must differ unless 48 random bits do, not just a 16-bit nonce in front of a
    // counter that starts at zero.
    assert_eq!(sequence_start(0), 0);
    // The top of the range is reachable: the start uses the upper bits too.
    let top = (1u64 << 48) - (1 << 32) - 1;
    assert_eq!(sequence_start(top), top);
    for random in [0, 1 << 20, 1 << 40, (1 << 48) - 1, u64::MAX] {
        let start = sequence_start(random);
        assert!(
            start + u64::from(u32::MAX) < 1 << 48,
            "2^32 ids fit in 12 hex digits after {start:x}"
        );
    }
    let ids: std::collections::HashSet<u64> =
        (0..64u64).map(|i| sequence_start(i << 42 | i)).collect();
    assert_eq!(ids.len(), 64, "distinct draws give distinct starts");
}

#[test]
fn a_burst_of_generated_ids_never_repeats() {
    let mut seen = std::collections::HashSet::with_capacity(20_000);
    for _ in 0..20_000 {
        let id = TaskId::generate();
        assert!(seen.insert(id.as_str().to_string()), "repeated id {id}");
    }
}

#[test]
fn every_id_issued_after_another_one_is_a_larger_payload() {
    let mut previous = value(CallId::generate());
    for _ in 0..1_000 {
        let current = value(CallId::generate());
        assert!(
            current > previous,
            "payload {current:012x} did not follow {previous:012x}"
        );
        previous = current;
    }
}

#[test]
fn ids_stay_unique_when_threads_generate_them_at_once() {
    let threads: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| {
                (0..2_000)
                    .map(|_| TurnId::generate().as_str().to_string())
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let mut seen = std::collections::HashSet::with_capacity(16_000);
    for thread in threads {
        for id in thread.join().expect("generator thread") {
            assert!(seen.insert(id.clone()), "repeated id {id}");
        }
    }
    assert_eq!(seen.len(), 16_000);
}

fn payload<T: AsRef<str>>(id: T) -> String {
    let s = id.as_ref();
    s[s.find('_').expect("generated ids carry a prefix") + 1..].to_string()
}

fn value<T: AsRef<str>>(id: T) -> u64 {
    u64::from_str_radix(&payload(id), 16).expect("12 hex digits")
}

#[test]
fn main_agent() {
    assert!(AgentId::main().is_main());
    assert!(!AgentId::generate().is_main());
    let json = serde_json::to_string(&AgentId::main()).expect("serialize main agent");
    assert_eq!(json, "\"main\"");
}
