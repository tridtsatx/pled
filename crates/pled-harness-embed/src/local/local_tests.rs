use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use pled_harness_memory::Embedder;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::catalog::{FileSpec, ModelSpec};
use super::download::download;
use super::safetensors::{f16_to_f32, read_matrix};
use super::wordpiece::WordPiece;
use super::{LocalError, embedder, release};

/// (path, Range header) of each request the fake server saw.
type RequestLog = Arc<Mutex<Vec<(String, Option<String>)>>>;

const TOKENIZER: &str = r###"{
  "normalizer": {"type": "BertNormalizer", "clean_text": true, "handle_chinese_chars": true,
                 "strip_accents": null, "lowercase": true},
  "pre_tokenizer": {"type": "BertPreTokenizer"},
  "model": {"type": "WordPiece", "unk_token": "[UNK]", "continuing_subword_prefix": "##",
            "max_input_chars_per_word": 100,
            "vocab": {"[UNK]": 0, "car": 1, "auto": 2, "##mobile": 3, "cake": 4, "pie": 5,
                      ",": 6, "cafe": 7}}
}"###;

/// Rows by token id: vehicles on axis 0, desserts on axis 1, "cafe" on axis 2.
const TABLE: [[f32; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [0.9, 0.1, 0.0],
    [0.9, 0.0, 0.1],
    [0.0, 1.0, 0.0],
    [0.0, 1.0, 0.2],
    [0.0, 0.0, 0.0],
    [0.0, 0.0, 1.0],
];

fn safetensors_bytes(rows: usize, cols: usize, dtype: &str, data: &[u8]) -> Vec<u8> {
    let header = format!(
        r#"{{"embeddings":{{"dtype":"{dtype}","shape":[{rows},{cols}],"data_offsets":[0,{}]}}}}"#,
        data.len()
    );
    let mut out = (header.len() as u64).to_le_bytes().to_vec();
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(data);
    out
}

fn model_files() -> Vec<(&'static str, Vec<u8>)> {
    let table: Vec<u8> = TABLE
        .iter()
        .flatten()
        .flat_map(|f| f.to_le_bytes())
        .collect();
    vec![
        ("model.safetensors", safetensors_bytes(8, 3, "F32", &table)),
        ("tokenizer.json", TOKENIZER.as_bytes().to_vec()),
        ("config.json", br#"{"normalize": true}"#.to_vec()),
    ]
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn spec_for(base_url: String, files: &[(&str, Vec<u8>)]) -> ModelSpec {
    ModelSpec {
        id: "toy".to_string(),
        description: "test model".to_string(),
        license: "MIT".to_string(),
        revision: "0123456789abcdef".to_string(),
        base_url,
        files: files
            .iter()
            .map(|(name, bytes)| FileSpec {
                name: name.to_string(),
                size: bytes.len() as u64,
                sha256: sha(bytes),
            })
            .collect(),
    }
}

fn write_model(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for (name, bytes) in model_files() {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
}

// ---------------------------------------------------------------- tokenizer

fn tokenizer() -> WordPiece {
    WordPiece::from_json(TOKENIZER.as_bytes()).unwrap()
}

#[test]
fn wordpiece_splits_normalises_and_drops_unknown_words() {
    let t = tokenizer();
    assert_eq!(t.encode("Automobile"), vec![2, 3], "auto + ##mobile");
    assert_eq!(
        t.encode("CAFÉ, Car"),
        vec![7, 6, 1],
        "accents stripped, comma is a token"
    );
    assert_eq!(
        t.encode("car,cake"),
        vec![1, 6, 4],
        "punctuation splits without spaces"
    );
    assert!(
        t.encode("zzz").is_empty(),
        "an unmatched word contributes nothing"
    );
    assert_eq!(t.encode("car zzz pie"), vec![1, 5]);
    assert!(t.encode("").is_empty());
    assert_eq!(t.id_bound(), 8);
}

#[test]
fn only_the_bert_wordpiece_pipeline_is_accepted() {
    let unigram = r#"{"model": {"type": "Unigram", "vocab": []}}"#;
    assert!(WordPiece::from_json(unigram.as_bytes()).is_err());
    let other_normalizer = TOKENIZER.replace("BertNormalizer", "NFC");
    assert!(WordPiece::from_json(other_normalizer.as_bytes()).is_err());
    assert!(WordPiece::from_json(b"not json").is_err());
}

// -------------------------------------------------------------- safetensors

#[test]
fn half_floats_convert() {
    assert_eq!(f16_to_f32(0x3C00), 1.0);
    assert_eq!(f16_to_f32(0xC000), -2.0);
    assert_eq!(f16_to_f32(0x3800), 0.5);
    assert_eq!(f16_to_f32(0), 0.0);
    assert!(
        (f16_to_f32(0x0001) - 5.960_464_5e-8).abs() < 1e-12,
        "subnormal"
    );
    assert!(f16_to_f32(0x7C00).is_infinite());
    assert!(f16_to_f32(0x7E00).is_nan());
}

#[test]
fn safetensors_reads_f32_and_f16_and_refuses_lies() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.safetensors");

    std::fs::write(
        &path,
        safetensors_bytes(1, 2, "F32", &[0, 0, 0x80, 0x3f, 0, 0, 0, 0x40]),
    )
    .unwrap();
    let m = read_matrix(&path, "embeddings").unwrap();
    assert_eq!((m.rows, m.cols, m.data), (1, 2, vec![1.0, 2.0]));

    std::fs::write(
        &path,
        safetensors_bytes(1, 2, "F16", &[0x00, 0x3c, 0x00, 0xc0]),
    )
    .unwrap();
    assert_eq!(
        read_matrix(&path, "embeddings").unwrap().data,
        vec![1.0, -2.0]
    );

    // Shape larger than the data, an unknown dtype, a missing tensor, a truncated file.
    std::fs::write(&path, safetensors_bytes(4, 2, "F32", &[0; 8])).unwrap();
    assert!(read_matrix(&path, "embeddings").is_err());
    std::fs::write(&path, safetensors_bytes(1, 2, "I8", &[0; 2])).unwrap();
    assert!(read_matrix(&path, "embeddings").is_err());
    std::fs::write(&path, safetensors_bytes(1, 2, "F32", &[0; 8])).unwrap();
    assert!(read_matrix(&path, "weights").is_err());
    let full = std::fs::read(&path).unwrap();
    std::fs::write(&path, &full[..full.len() - 3]).unwrap();
    assert!(read_matrix(&path, "embeddings").is_err());
    std::fs::write(&path, [255u8; 8]).unwrap();
    assert!(
        read_matrix(&path, "embeddings").is_err(),
        "absurd header length"
    );
}

// -------------------------------------------------------------------- model

#[test]
fn static_model_pools_normalises_and_ranks_synonyms() {
    let dir = tempfile::tempdir().unwrap();
    write_model(dir.path());
    let m = super::model::StaticModel::load(dir.path()).unwrap();
    assert_eq!(m.dim(), 3);
    let car = m.embed("car");
    assert!((car[0] - 1.0).abs() < 1e-6, "unit length: {car:?}");
    let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let auto = m.embed("automobile");
    assert!((norm(&auto) - 1.0).abs() < 1e-5);
    let cake = m.embed("cake and pie");
    let cos = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    assert!(cos(&car, &auto) > 0.9);
    assert!(cos(&car, &cake) < 0.1);
    assert_eq!(
        m.embed("zzz qqq"),
        vec![0.0; 3],
        "no known token: the zero vector"
    );
}

// ----------------------------------------------------------------- download

#[derive(Default)]
struct Behaviour {
    ignore_range: bool,
    /// Serve these bytes instead of the real ones (name -> bytes).
    override_body: HashMap<String, Vec<u8>>,
}

/// A static-file HTTP server with `Range` support. Returns its port and every
/// `(path, range header)` it was asked for.
async fn serve(files: Vec<(&'static str, Vec<u8>)>, behaviour: Behaviour) -> (u16, RequestLog) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked: RequestLog = Arc::default();
    let log = asked.clone();
    let files: HashMap<String, Vec<u8>> = files
        .into_iter()
        .map(|(n, b)| (format!("/m/{n}"), b))
        .collect();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 2048];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match socket.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            let head = String::from_utf8_lossy(&buf).to_string();
            let path = head
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("")
                .to_string();
            let range = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("range: bytes=")
                        .map(str::to_string)
                })
                .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
            log.lock()
                .unwrap()
                .push((path.clone(), range.map(|r| r.to_string())));
            let body = behaviour
                .override_body
                .get(path.trim_start_matches("/m/"))
                .or_else(|| files.get(&path));
            let Some(body) = body else {
                let _ = socket
                    .write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                continue;
            };
            let (status, extra, start) = match range {
                Some(from) if !behaviour.ignore_range && from <= body.len() => (
                    "206 Partial Content",
                    format!(
                        "Content-Range: bytes {from}-{}/{}\r\n",
                        body.len() - 1,
                        body.len()
                    ),
                    from,
                ),
                _ => ("200 OK", String::new(), 0),
            };
            let payload = &body[start..];
            let head = format!(
                "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(payload).await;
        }
    });
    (port, asked)
}

fn client() -> pled_harness_net::HttpClient {
    pled_harness_net::HttpClient::from_client(reqwest::Client::new())
}

async fn run(
    spec: &ModelSpec,
    models: &Path,
) -> (Result<std::path::PathBuf, LocalError>, Vec<(u64, u64)>) {
    let mut seen = Vec::new();
    let res = download(spec, models, &client(), &mut |p| {
        seen.push((p.done, p.total))
    })
    .await;
    (res, seen)
}

#[tokio::test]
async fn download_verifies_installs_and_the_model_loads() {
    let files = model_files();
    let (port, asked) = serve(files.clone(), Behaviour::default()).await;
    let spec = spec_for(format!("http://127.0.0.1:{port}/m"), &files);
    let models = tempfile::tempdir().unwrap();

    let (res, progress) = run(&spec, models.path()).await;
    let dir = res.unwrap();
    assert_eq!(dir, spec.dir(models.path()));
    assert!(spec.is_installed(models.path()));
    let staging = dir.with_file_name(format!(
        ".partial-{}",
        dir.file_name().unwrap().to_string_lossy()
    ));
    assert!(!staging.exists(), "the staging directory is gone");
    let last = progress.last().unwrap();
    assert_eq!(last.0, spec.total_bytes());
    assert_eq!(last.1, spec.total_bytes());
    assert_eq!(asked.lock().unwrap().len(), 3);

    // Installed: a second call makes no request; the embedder works and is cached.
    let (again, _) = run(&spec, models.path()).await;
    assert!(again.is_ok());
    assert_eq!(asked.lock().unwrap().len(), 3);
    let e = tokio::task::spawn_blocking({
        let (spec, models) = (spec.clone(), models.path().to_path_buf());
        move || {
            let e = embedder(&spec, &models).unwrap();
            let same = embedder(&spec, &models).unwrap();
            assert!(Arc::ptr_eq(&e, &same), "one cached instance");
            let v = e.embed(&["automobile".to_string()]).unwrap();
            release();
            (e.id().to_string(), v)
        }
    })
    .await
    .unwrap();
    assert_eq!(e.0, "local:toy@01234567");
    assert_eq!(e.1[0].len(), 3);
}

#[tokio::test]
async fn a_server_that_never_returns_headers_cannot_hold_the_download_slot() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let spec = spec_for(
        format!("http://{}/m", listener.local_addr().unwrap()),
        &model_files(),
    );
    let models = tempfile::tempdir().unwrap();
    let mut download = std::pin::pin!(run(&spec, models.path()));
    let (mut socket, _) = tokio::select! {
        result = &mut download => panic!("unexpected completion: {result:?}"),
        accepted = listener.accept() => accepted.unwrap(),
    };
    let mut buf = [0; 1024];
    tokio::select! {
        result = &mut download => panic!("unexpected completion: {result:?}"),
        read = socket.read(&mut buf) => assert!(read.unwrap() > 0),
    }
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(61)).await;
    let (result, progress) = tokio::time::timeout(std::time::Duration::from_secs(1), download)
        .await
        .expect("stalled headers must time out");
    assert!(matches!(result, Err(LocalError::Http(message)) if message.contains("no data")));
    assert!(progress.is_empty());
    assert!(!spec.is_installed(models.path()));
}

#[tokio::test]
async fn checksum_mismatch_installs_nothing() {
    let files = model_files();
    let mut tampered = files[0].1.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xff; // same size, different content
    let behaviour = Behaviour {
        override_body: HashMap::from([("model.safetensors".to_string(), tampered)]),
        ..Default::default()
    };
    let (port, _) = serve(files.clone(), behaviour).await;
    let spec = spec_for(format!("http://127.0.0.1:{port}/m"), &files);
    let models = tempfile::tempdir().unwrap();

    let (res, _) = run(&spec, models.path()).await;
    assert!(
        matches!(res, Err(LocalError::ChecksumMismatch { .. })),
        "{res:?}"
    );
    assert!(!spec.dir(models.path()).exists(), "nothing installed");
    assert!(!spec.is_installed(models.path()));
    let staging = spec
        .dir(models.path())
        .with_file_name(".partial-toy-01234567");
    assert!(
        !staging.join("model.safetensors.part").exists(),
        "the bad file is deleted"
    );
    assert!(!staging.join("model.safetensors").exists());
    assert!(matches!(
        embedder(&spec, models.path()),
        Err(LocalError::NotDownloaded { .. })
    ));
}

#[tokio::test]
async fn a_body_longer_than_the_pinned_size_is_refused() {
    let files = model_files();
    let mut long = files[1].1.clone();
    long.extend_from_slice(b" padding that was never promised");
    let behaviour = Behaviour {
        override_body: HashMap::from([("tokenizer.json".to_string(), long)]),
        ..Default::default()
    };
    let (port, _) = serve(files.clone(), behaviour).await;
    let spec = spec_for(format!("http://127.0.0.1:{port}/m"), &files);
    let models = tempfile::tempdir().unwrap();
    let (res, _) = run(&spec, models.path()).await;
    assert!(
        matches!(res, Err(LocalError::SizeMismatch { .. })),
        "{res:?}"
    );
    assert!(!spec.dir(models.path()).exists());
}

#[tokio::test]
async fn an_interrupted_download_resumes_with_a_range_request() {
    let files = model_files();
    let (port, asked) = serve(files.clone(), Behaviour::default()).await;
    let spec = spec_for(format!("http://127.0.0.1:{port}/m"), &files);
    let models = tempfile::tempdir().unwrap();
    let staging = spec
        .dir(models.path())
        .with_file_name(".partial-toy-01234567");
    std::fs::create_dir_all(&staging).unwrap();
    let half = files[0].1.len() / 2;
    std::fs::write(staging.join("model.safetensors.part"), &files[0].1[..half]).unwrap();

    let (res, _) = run(&spec, models.path()).await;
    res.unwrap();
    assert!(spec.is_installed(models.path()));
    let asked = asked.lock().unwrap();
    assert_eq!(
        asked[0],
        ("/m/model.safetensors".to_string(), Some(half.to_string()))
    );
}

#[tokio::test]
async fn a_server_that_ignores_range_restarts_the_file() {
    let files = model_files();
    let behaviour = Behaviour {
        ignore_range: true,
        ..Default::default()
    };
    let (port, _) = serve(files.clone(), behaviour).await;
    let spec = spec_for(format!("http://127.0.0.1:{port}/m"), &files);
    let models = tempfile::tempdir().unwrap();
    let staging = spec
        .dir(models.path())
        .with_file_name(".partial-toy-01234567");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(staging.join("model.safetensors.part"), &files[0].1[..10]).unwrap();
    let (res, _) = run(&spec, models.path()).await;
    res.unwrap();
    assert!(spec.is_installed(models.path()));
}

#[tokio::test]
async fn plain_http_to_a_remote_host_is_refused_without_a_request() {
    let files = model_files();
    let spec = spec_for("http://example.com/m".to_string(), &files);
    let models = tempfile::tempdir().unwrap();
    let (res, _) = run(&spec, models.path()).await;
    assert!(matches!(res, Err(LocalError::Http(_))), "{res:?}");
}

#[tokio::test]
async fn a_missing_file_is_an_http_error_and_installs_nothing() {
    let files = model_files();
    let (port, _) = serve(files[..2].to_vec(), Behaviour::default()).await;
    let spec = spec_for(format!("http://127.0.0.1:{port}/m"), &files);
    let models = tempfile::tempdir().unwrap();
    let (res, _) = run(&spec, models.path()).await;
    assert!(matches!(res, Err(LocalError::Http(_))), "{res:?}");
    assert!(!spec.dir(models.path()).exists());
}

#[test]
fn the_catalog_pins_the_default_model() {
    let spec = super::catalog::find("").unwrap();
    assert_eq!(spec.id, "potion-base-8M");
    assert_eq!(spec.revision.len(), 40);
    assert!(
        spec.files
            .iter()
            .all(|f| f.sha256.len() == 64 && f.size > 0)
    );
    assert_eq!(spec.embedder_id(), "local:potion-base-8M@bf8b0566");
    assert!(spec.base_url.starts_with("https://"));
    assert!(super::catalog::find("potion-BASE-8m").is_some());
    assert!(super::catalog::find("nope").is_none());
}

/// Against the real `potion-base-8M` files: `PLED_TEST_POTION_DIR=<dir with model.safetensors,
/// tokenizer.json, config.json> cargo test -p pled-harness-embed real_model -- --ignored`.
#[test]
#[ignore = "needs the downloaded potion-base-8M files"]
fn real_model_ranks_related_text_higher() {
    let dir = std::env::var("PLED_TEST_POTION_DIR").expect("PLED_TEST_POTION_DIR");
    let m = super::model::StaticModel::load(Path::new(&dir)).unwrap();
    assert_eq!(m.dim(), 256);
    let cos =
        |a: &str, b: &str| -> f32 { m.embed(a).iter().zip(m.embed(b)).map(|(x, y)| x * y).sum() };
    let related = cos(
        "how do I build the project in release mode",
        "cargo build --release compiles optimized binaries",
    );
    let unrelated = cos(
        "how do I build the project in release mode",
        "my grandmother bakes apple pie on sundays",
    );
    eprintln!("related {related:.3} unrelated {unrelated:.3}");
    assert!(related > unrelated + 0.1);
    assert!(cos("automobile", "car") > cos("automobile", "banana"));
}
