#[test]
fn browser_open_rejects_file_and_metadata() {
    let mut s = dream_browser::BrowserSession::new(std::env::temp_dir());
    assert!(s.open("file:///etc/passwd").is_err());
    assert!(s.open("http://169.254.169.254/latest/meta-data/").is_err());
    assert!(s.open("--screenshot=/tmp/x.png").is_err());
}
#[cfg(unix)]
#[test]
fn verify_page_symlink_escape_refused() {
    let d = std::env::temp_dir().join(format!(
        "dream-verify-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", d.join("page.html")).unwrap();
    assert!(dream_browser::verify_local_page(&d, "page.html", &[], &d.join("shots")).is_err());
}
