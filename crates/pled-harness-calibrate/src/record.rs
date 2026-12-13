//! The raw record of a run: one JSON line per request, written as it happens so an
//! interrupted run keeps what it measured. A line holds counts, timings and a label, never
//! prompt text, headers or credentials.

use std::io::Write;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tokio::time::Instant;

use crate::target::{Probe, Reading, SendError, Target};

#[cfg(test)]
#[path = "record_tests.rs"]
mod record_tests;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Record {
    pub seq: u32,
    /// Seconds since the run started.
    pub at_s: f64,
    pub scenario: String,
    pub label: String,
    /// Messages in the request.
    pub messages: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub ttft_ms: Option<u64>,
    pub total_ms: u64,
    pub error: Option<String>,
}

pub trait Sink: Send + Sync {
    fn write(&self, record: &Record);
}

/// JSON lines to a file, flushed per line.
pub struct JsonlSink<W: Write + Send>(Mutex<W>);

impl<W: Write + Send> JsonlSink<W> {
    pub fn new(out: W) -> Self {
        Self(Mutex::new(out))
    }
}

impl<W: Write + Send> Sink for JsonlSink<W> {
    fn write(&self, record: &Record) {
        let mut out = self.0.lock().unwrap_or_else(|p| p.into_inner());
        // A record that cannot be written must not stop a measurement that cost money.
        if let Ok(line) = serde_json::to_string(record) {
            let _ = writeln!(out, "{line}");
            let _ = out.flush();
        }
    }
}

/// Keeps the records in memory (tests).
#[derive(Default)]
pub struct MemorySink(pub Mutex<Vec<Record>>);

impl Sink for MemorySink {
    fn write(&self, record: &Record) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(record.clone());
    }
}

/// The one place requests go through: sends, times and records.
#[derive(Clone)]
pub struct Recorder {
    sink: Arc<dyn Sink>,
    started: Instant,
    seq: Arc<Mutex<u32>>,
}

impl Recorder {
    pub fn new(sink: Arc<dyn Sink>) -> Self {
        Self {
            sink,
            started: Instant::now(),
            seq: Arc::new(Mutex::new(0)),
        }
    }

    pub async fn send(
        &self,
        target: &dyn Target,
        scenario: &str,
        label: &str,
        probe: &Probe,
    ) -> Result<Reading, SendError> {
        let result = target.send(probe).await;
        let seq = {
            let mut seq = self.seq.lock().unwrap_or_else(|p| p.into_inner());
            *seq += 1;
            *seq
        };
        let mut record = Record {
            seq,
            at_s: self.started.elapsed().as_secs_f64(),
            scenario: scenario.to_string(),
            label: label.to_string(),
            messages: probe.messages.len(),
            input_tokens: 0,
            output_tokens: 0,
            cache_read: 0,
            cache_write: 0,
            ttft_ms: None,
            total_ms: 0,
            error: None,
        };
        match &result {
            Ok(reading) => {
                record.input_tokens = reading.usage.input_tokens;
                record.output_tokens = reading.usage.output_tokens;
                record.cache_read = reading.usage.cache_read_tokens;
                record.cache_write = reading.usage.cache_write_tokens;
                record.ttft_ms = reading.ttft_ms;
                record.total_ms = reading.total_ms;
            }
            Err(err) => record.error = Some(err.to_string()),
        }
        self.sink.write(&record);
        result
    }
}
