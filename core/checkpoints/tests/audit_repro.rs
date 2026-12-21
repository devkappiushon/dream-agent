use dream_checkpoints::*;
fn dirs() -> (std::path::PathBuf, std::path::PathBuf) {
    let b = std::env::temp_dir().join(format!(
        "dream-ckpt-audit-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let ws = b.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    (ws, b.join("data"))
}
#[cfg(unix)]
#[test]
fn secret_via_innocent_symlink_not_copied() {
    let (ws, data) = dirs();
    std::fs::write(ws.join(".env"), "SECRET").unwrap();
    std::os::unix::fs::symlink(ws.join(".env"), ws.join("notes.txt")).unwrap();
    let store = CheckpointStore::new(&data).unwrap();
    let ck = store.create(&ws, "x", None).unwrap();
    assert!(
        ck.files.iter().all(|f| f.rel_path != "notes.txt"),
        "{:?}",
        ck.files
    );
}
#[test]
fn corrupt_checkpoint_restore_does_not_delete_current() {
    let (ws, data) = dirs();
    std::fs::write(ws.join("a.txt"), "orig").unwrap();
    let store = CheckpointStore::new(&data).unwrap();
    let ck = store.create(&ws, "x", None).unwrap();
    std::fs::write(
        data.join("checkpoints").join(&ck.id).join("files/a.txt"),
        "tampered",
    )
    .unwrap();
    std::fs::write(ws.join("new.txt"), "new work").unwrap();
    assert!(store.restore(&ws, &ck.id).is_err());
    assert_eq!(
        std::fs::read_to_string(ws.join("new.txt")).unwrap(),
        "new work"
    );
}
#[cfg(unix)]
#[test]
fn restore_parent_symlink_escape_refused() {
    let (ws, data) = dirs();
    std::fs::create_dir_all(ws.join("sub")).unwrap();
    std::fs::write(ws.join("sub/a.txt"), "orig").unwrap();
    let store = CheckpointStore::new(&data).unwrap();
    let ck = store.create(&ws, "x", None).unwrap();
    let outside = std::env::temp_dir().join(format!("dream-ckpt-out-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::remove_dir_all(ws.join("sub")).unwrap();
    std::os::unix::fs::symlink(&outside, ws.join("sub")).unwrap();
    assert!(store.restore(&ws, &ck.id).is_err());
    assert!(!outside.join("a.txt").exists());
}
