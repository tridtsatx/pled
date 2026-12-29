use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use pled_harness_transport::{TransportError, TransportModel, TransportStatus, TurnStream};
use pled_harness_types::{Message, StopReason};

use super::*;

#[derive(Default)]
struct Log {
    inputs: std::sync::Mutex<Vec<String>>,
    opened: AtomicUsize,
}

struct FakeTransport(Arc<Log>);
struct FakeSession(Arc<Log>);

#[async_trait]
impl LoopTransport for FakeTransport {
    fn id(&self) -> &str {
        "fake-cli"
    }
    async fn status(&self) -> TransportStatus {
        TransportStatus {
            installed: true,
            version: None,
            signed_in: Some(true),
            detail: String::new(),
            login_hint: String::new(),
        }
    }
    async fn models(&self) -> Result<Vec<TransportModel>, TransportError> {
        Ok(Vec::new())
    }
    async fn open(&self, _spec: SessionSpec) -> Result<Box<dyn TransportSession>, TransportError> {
        self.0.opened.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeSession(Arc::clone(&self.0))))
    }
}

#[async_trait]
impl TransportSession for FakeSession {
    fn external_id(&self) -> Option<String> {
        None
    }
    async fn send(
        &self,
        input: UserInput,
    ) -> Result<pled_harness_transport::TurnStream, TransportError> {
        let n = {
            let mut inputs = self.0.inputs.lock().unwrap();
            inputs.push(input.text);
            inputs.len() as u64
        };
        let events = vec![
            Ok(TransportEvent::Stream(StreamEvent::TextDelta {
                text: "OK".into(),
            })),
            Ok(TransportEvent::TurnEnd {
                stop: StopReason::EndTurn,
                usage: Usage {
                    input_tokens: 1_000 * n,
                    cache_read_tokens: 900 * n.saturating_sub(1),
                    ..Usage::default()
                },
            }),
        ];
        let stream: TurnStream = Box::pin(futures::stream::iter(events));
        Ok(stream)
    }
    async fn interrupt(&self) -> Result<(), TransportError> {
        Ok(())
    }
    async fn set_model(&self, _model: &str, _effort: Option<Effort>) -> Result<(), TransportError> {
        Ok(())
    }
    async fn close(&self) {}
}

fn target(log: &Arc<Log>) -> LoopTarget {
    LoopTarget::new(
        Arc::new(FakeTransport(Arc::clone(log))),
        "model",
        None,
        McpServerSpec {
            command: PathBuf::from("pled"),
            args: Vec::new(),
            tools: Vec::new(),
            http: None,
        },
        PathBuf::from("."),
    )
}

fn probe(messages: Vec<Message>) -> Probe {
    Probe {
        system: "sys".into(),
        messages,
        effort: None,
        max_output_tokens: 16,
        cache_key: "k".into(),
    }
}

#[tokio::test]
async fn the_first_probe_is_flattened_and_later_ones_send_only_their_new_message() {
    let log = Arc::new(Log::default());
    let target = target(&log);
    let first = vec![
        Message::user("one"),
        Message::assistant_text("two"),
        Message::user("three"),
    ];
    let r1 = target.send(&probe(first.clone())).await.unwrap();
    let mut second = first.clone();
    second.push(Message::assistant_text("four"));
    second.push(Message::user("five"));
    let r2 = target.send(&probe(second.clone())).await.unwrap();
    let r3 = target.send(&probe(second)).await.unwrap();

    let inputs = log.inputs.lock().unwrap().clone();
    assert!(
        inputs[0].contains("one") && inputs[0].contains("three"),
        "{inputs:?}"
    );
    assert_eq!(inputs[1], "five");
    assert_eq!(inputs[2], REPEAT_TEXT);
    assert_eq!(
        log.opened.load(Ordering::SeqCst),
        1,
        "one session per cache key"
    );
    assert_eq!(
        (r1.usage.input_tokens, r2.usage.cache_read_tokens),
        (1_000, 900)
    );
    assert_eq!(r3.text, "OK");
    assert!(!target.can_cut());
    assert_eq!(target.label(), "fake-cli/model");
}

#[tokio::test]
async fn each_quality_task_starts_from_its_own_records_not_a_previous_answer() {
    let log = Arc::new(Log::default());
    let target = target(&log);
    let mut opts = crate::Options::new(1, "2026-12-11".into());
    opts.quality_seeds = 1;
    let rec = crate::record::Recorder::new(Arc::new(crate::MemorySink::default()));
    let result = crate::quality::run(&target, &rec, &opts, 2_000, &|_| {})
        .await
        .unwrap();
    assert_eq!(result.trials.len(), 8);
    let inputs = log.inputs.lock().unwrap();
    assert_eq!(inputs.len(), 9);
    assert!(inputs.iter().all(|text| text.contains("What is")));
    assert_eq!(log.opened.load(Ordering::SeqCst), 9);
}

#[tokio::test]
async fn a_probe_shorter_than_the_session_cannot_be_sent() {
    let log = Arc::new(Log::default());
    let target = target(&log);
    let long = vec![
        Message::user("a"),
        Message::assistant_text("b"),
        Message::user("c"),
    ];
    target.send(&probe(long)).await.unwrap();
    let err = target
        .send(&probe(vec![Message::user("a")]))
        .await
        .unwrap_err();
    assert!(matches!(err, SendError::Unsupported(_)), "{err}");
}
