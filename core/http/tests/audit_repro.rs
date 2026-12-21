#[test]
fn curl_fallback_cannot_read_local_files_or_options() {
    assert!(dream_http::get_string("file:///etc/hostname", "test").is_err());
    assert!(dream_http::get_string("--output=/tmp/dream-curl-pwn", "test").is_err());
}
