use dream_permissions::*;
#[test]
fn observe_denies_memory_write() {
    let mut e = PermissionEngine::new(Policy::with_mode(Mode::Observe));
    assert_eq!(
        e.check(Category::MemoryWrite, "memory:write"),
        Decision::Deny
    );
}
#[test]
fn path_allowlist_rejects_empty_root_and_traversal() {
    let e = PermissionEngine::new(
        Policy::with_mode(Mode::Supervised)
            .allow_path("")
            .allow_path("/home/user/work"),
    );
    assert!(!e.path_allowed("/etc/passwd"));
    assert!(!e.path_allowed("/home/user/work/../secret"));
    assert!(e.path_allowed("/home/user/work/notes.txt"));
}
