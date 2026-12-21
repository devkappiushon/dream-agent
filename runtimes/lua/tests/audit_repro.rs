use dream_lua::*;
use std::path::PathBuf;
fn ws() -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "dream-lua-audit-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn skill(caps: &[&str]) -> LuaSkill {
    LuaSkill {
        name: "s".into(),
        description: String::new(),
        capabilities: caps.iter().map(|s| s.to_string()).collect(),
        source_path: "s.lua".into(),
    }
}
#[test]
fn cyclic_return_errors() {
    let src =
        "local s={} function s.execute(c) local t={success=true} t.self=t return t end return s";
    assert!(LuaExecutor::execute_source(
        &skill(&[]),
        src,
        &ExecutionContext::new(ws()),
        &serde_json::json!({})
    )
    .is_err());
}
#[test]
fn print_log_capped() {
    let src="local s={} function s.execute(c) local x=string.rep('x',100000) for i=1,100 do print(x) end return {success=true} end return s";
    let out = LuaExecutor::execute_source(
        &skill(&[]),
        src,
        &ExecutionContext::new(ws()),
        &serde_json::json!({}),
    )
    .unwrap();
    let total: usize = out["print_log"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().len())
        .sum();
    assert!(total <= 300_000, "print log {total}");
}
#[cfg(unix)]
#[test]
fn list_files_symlink_cycle_terminates() {
    let d = ws();
    std::fs::create_dir_all(d.join("a")).unwrap();
    std::os::unix::fs::symlink(&d, d.join("a/loop")).unwrap();
    let src="local s={} function s.execute(c) return {success=true,files=c.tools.list_files({path='.'})} end return s";
    let out = LuaExecutor::execute_source(
        &skill(&["list_files"]),
        src,
        &ExecutionContext::new(d),
        &serde_json::json!({}),
    )
    .unwrap();
    assert_eq!(out["success"], true);
}
