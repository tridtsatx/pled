use super::*;

#[test]
fn multipart_encodes_fields_and_binary_file() {
    let (content_type, body) = MultipartBuilder::with_boundary("testbound")
        .field("model", "whisper-1")
        .file("file", "audio.wav", "audio/wav", b"RIFFDATA")
        .finish();
    assert_eq!(content_type, "multipart/form-data; boundary=testbound");
    let text = String::from_utf8(body).expect("utf8 body");
    assert!(text.contains(
        "--testbound\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\nwhisper-1\r\n"
    ));
    assert!(text.contains(
        "--testbound\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFFDATA\r\n"
    ));
    assert!(text.ends_with("--testbound--\r\n"));
}
