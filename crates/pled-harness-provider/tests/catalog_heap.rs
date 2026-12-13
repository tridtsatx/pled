//! A separate test binary so no other test can allocate during the measurement.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use pled_harness_provider::{opencode, reference};

struct Counting;

#[global_allocator]
static ALLOC: Counting = Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forward the original pointer and layout to System; counters never allocate.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let live = LIVE.fetch_add(layout.size(), Relaxed) + layout.size();
            PEAK.fetch_max(live, Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }
}

fn measure<T>(label: &str, parse: impl FnOnce() -> T) -> (T, usize) {
    let base = LIVE.load(Relaxed);
    PEAK.store(base, Relaxed);
    let output = parse();
    let peak = PEAK.load(Relaxed) - base;
    let retained = LIVE.load(Relaxed) - base;
    eprintln!("{label}: peak={peak} retained={retained} bytes");
    (output, peak)
}

// Like models.dev: ~230 providers sharing ~2500 distinct models, ~9000 listings.
fn catalog() -> String {
    let mut json = String::from("{");
    for host in 0..230 {
        write!(json, r#""host-{host}":{{"id":"host-{host}","models":{{"#).unwrap();
        for row in 0..40 {
            if row != 0 {
                json.push(',');
            }
            let id = (host * 40 + row) % 2500;
            write!(json, r#""vendor/model-{id}":{{"id":"vendor/model-{id}","name":"Model {id}","family":"model","tool_call":true,"attachment":true,"reasoning":true,"release_date":"2026-03-01","modalities":{{"input":["text","image"],"output":["text"]}},"limit":{{"context":200000,"output":64000}},"cost":{{"input":2,"output":10,"cache_read":0.2}},"reasoning_options":[{{"type":"effort","values":["low","medium","high"]}}]}}"#).unwrap();
        }
        json.push_str("}},");
    }
    json.push_str(r#""opencode":{"models":{"free":{"id":"zen-free","cost":{"input":0,"output":0}},"paid":{"id":"zen-paid","cost":{"input":0,"output":2}}}}}"#);
    json
}

#[test]
fn startup_catalog_heap() {
    let json = catalog();
    eprintln!("input: {} bytes", json.len());
    let (free, zen_peak) = measure("OpenCode", || {
        opencode::parse_free_models(json.as_bytes()).unwrap()
    });
    assert_eq!(free.len(), 1);
    assert_eq!(free[0].route.model, "zen-free");

    let blob = ruzstd::encoding::compress_to_vec(
        json.as_bytes(),
        ruzstd::encoding::CompressionLevel::Fastest,
    );
    let (index, ref_peak) = measure("reference zstd", || reference::parse_blob(&blob).unwrap());
    assert_eq!(index.len(), 2502);
    assert!(index.resolve("model-129").unwrap().entry.vision);
    assert!(
        zen_peak < 1024 * 1024,
        "unrelated providers retained: {zen_peak}"
    );
    assert!(ref_peak < 10 * 1024 * 1024, "reference peak: {ref_peak}");
}
