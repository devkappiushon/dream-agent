#[test]
fn fetch_page_refuses_file_and_metadata() {
    assert!(dream_research::fetch_page("file:///etc/hostname").is_err());
    assert!(dream_research::fetch_page("http://169.254.169.254/latest/meta-data/").is_err());
}
#[test]
fn extract_title_unicode_no_panic() {
    let html = "\u{130}<title>\u{130}stanbul</title>";
    assert_eq!(
        dream_research::extract_title(html).as_deref(),
        Some("\u{130}stanbul")
    );
}
