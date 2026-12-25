use super::valid_blob_session_id;

#[test]
fn valid_blob_session_id_blocks_path_traversal() {
    for ok in ["ses-1", "pled-attach-0123abcd", "a.b_c-9"] {
        assert!(valid_blob_session_id(ok), "{ok}");
    }
    for bad in [
        "", ".", "..", "../evil", "a/b", "a\\b", "ses\0id", "ses id", "/abs",
    ] {
        assert!(!valid_blob_session_id(bad), "{bad}");
    }
}
