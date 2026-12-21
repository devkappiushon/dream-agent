use dream_permissions::{Category, Mode, PermissionEngine, Policy};
use dream_tools::{ToolContext, ToolRegistry};
use std::path::PathBuf;
fn ctx() -> (ToolContext, PathBuf) {
    let d = std::env::temp_dir().join(format!(
        "dream-audit-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    (
        ToolContext {
            workspace_root: d.clone(),
            terminal_timeout_secs: 5,
            checkpoint_dir: None,
            history_path: None,
            data_dir: None,
        },
        d,
    )
}
fn perms() -> PermissionEngine {
    PermissionEngine::new(
        Policy::with_mode(Mode::Autonomous)
            .grant(Category::FilesystemRead)
            .grant(Category::FilesystemWrite)
            .grant(Category::Terminal)
            .grant(Category::Browser)
            .grant(Category::ComputerControl)
            .allow_command("git")
            .allow_command("echo"),
    )
}
#[tokio::test]
async fn fs_append_preserves_binary() {
    let (c, d) = ctx();
    std::fs::write(d.join("b.bin"), [0xff, 0xfe, 1]).unwrap();
    let r = ToolRegistry::execute(
        "fs_append",
        &serde_json::json!({"path":"b.bin","content":"x"}),
        &c,
        &mut perms(),
    )
    .await;
    assert!(r.success, "{}", r.output);
    assert_eq!(
        std::fs::read(d.join("b.bin")).unwrap(),
        vec![0xff, 0xfe, 1, b'x']
    );
}
#[tokio::test]
async fn fs_copy_onto_itself_preserves_and_delete_root_refused() {
    let (c, d) = ctx();
    std::fs::write(d.join("a.txt"), "keep").unwrap();
    let r = ToolRegistry::execute(
        "fs_copy",
        &serde_json::json!({"from":"a.txt","to":"a.txt"}),
        &c,
        &mut perms(),
    )
    .await;
    assert!(!r.success);
    assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "keep");
    let r = ToolRegistry::execute(
        "fs_delete",
        &serde_json::json!({"path":"."}),
        &c,
        &mut perms(),
    )
    .await;
    assert!(!r.success);
    assert!(d.join("a.txt").exists());
}
#[tokio::test]
async fn screenshot_out_confined() {
    let (c, d) = ctx();
    let outside = std::env::temp_dir().join("dream-audit-outside-shot.png");
    let r = ToolRegistry::execute(
        "browser_shot",
        &serde_json::json!({"out":outside.to_string_lossy()}),
        &c,
        &mut perms(),
    )
    .await;
    assert!(!r.success && r.output.contains("escapes"), "{}", r.output);
    let _ = d;
}
#[test]
fn calc_deep_nesting_errors_not_crashes() {
    let expr = "(".repeat(5000) + "1" + &")".repeat(5000);
    assert!(dream_tools::calc::evaluate(&expr).is_err());
}
#[test]
fn redact_separate_and_json_secrets() {
    let out=dream_tools::redact_secrets("--password hunter2 Authorization: Bearer abcdefghij {\"password\": \"hunter3\"} https://user:hunter4@example.com/");
    assert!(
        !out.contains("hunter2")
            && !out.contains("abcdefghij")
            && !out.contains("hunter3")
            && !out.contains("hunter4"),
        "{out}"
    );
}
#[test]
fn git_alias_push_blocked() {
    assert!(ToolRegistry::blocked_subcommand_reason("git -c alias.p=push p").is_some());
    assert!(
        ToolRegistry::blocked_subcommand_reason("git -c core.fsmonitor=touch status").is_some()
    );
}
