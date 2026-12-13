use std::sync::Arc;

use async_trait::async_trait;
use pled_harness_types::{Message, Usage};

use super::*;
use crate::target::{Reading, SendError};

struct Canned(Result<Reading, String>);

#[async_trait]
impl Target for Canned {
    fn label(&self) -> String {
        "canned".into()
    }
    fn can_cut(&self) -> bool {
        true
    }
    async fn send(&self, _probe: &Probe) -> Result<Reading, SendError> {
        self.0.clone().map_err(SendError::Failed)
    }
}

/// A buffer the sink and the test both hold.
#[derive(Clone, Default)]
struct Shared(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Shared {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn probe() -> Probe {
    Probe {
        system: "system text that must not be written".into(),
        messages: vec![Message::user("user text that must not be written")],
        effort: None,
        max_output_tokens: 16,
        cache_key: "key".into(),
    }
}

#[tokio::test]
async fn a_request_becomes_one_json_line_of_counts_and_timings() {
    let reading = Reading {
        usage: Usage {
            input_tokens: 1000,
            output_tokens: 3,
            cache_read_tokens: 900,
            cache_write_tokens: 100,
            ..Usage::default()
        },
        ttft_ms: Some(120),
        total_ms: 150,
        text: "OK".into(),
        reasoning: None,
    };
    let buf = Shared::default();
    let rec = Recorder::new(Arc::new(JsonlSink::new(buf.clone())));
    rec.send(&Canned(Ok(reading)), "append", "turn 3", &probe())
        .await
        .unwrap();
    let text = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
    let line: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(line["scenario"], "append");
    assert_eq!(line["cache_read"], 900);
    assert_eq!(line["input_tokens"], 1000);
    assert_eq!(line["ttft_ms"], 120);
    assert!(!text.contains("must not be written"), "{text}");
}

#[tokio::test]
async fn a_failed_request_is_recorded_with_its_error() {
    let sink = Arc::new(MemorySink::default());
    let rec = Recorder::new(sink.clone());
    let err = rec
        .send(&Canned(Err("boom".into())), "cut", "x", &probe())
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "boom");
    let records = sink.0.lock().unwrap();
    assert_eq!(records[0].error.as_deref(), Some("boom"));
    assert_eq!(records[0].seq, 1);
}
