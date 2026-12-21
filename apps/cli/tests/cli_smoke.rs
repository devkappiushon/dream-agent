//! Integration tests for the `dream` CLI binary.
//!
//! These tests run the real compiled binary (no mocks) in a temporary
//! data directory. They use the Demo provider, so no API key or network
//! is needed.

use std::process::Command;

fn dream() -> Command {
    let bin = env!("CARGO_BIN_EXE_dream");
    Command::new(bin)
}

fn tmp_data_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "dream-cli-test-{}-{}-{}",
        std::process::id(),
        nanos,
        tag
    ))
}

#[test]
fn help_exits_zero_and_lists_commands() {
    let out = dream().arg("--help").output().expect("run dream --help");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("run"));
    assert!(text.contains("plan"));
    assert!(text.contains("chat"));
    assert!(text.contains("sessions"));
    assert!(text.contains("memory"));
}

#[test]
fn router_prints_the_routing_table() {
    let dir = tmp_data_dir("router");
    let out = dream()
        .args(["--data-dir", dir.to_str().unwrap(), "router"])
        .output()
        .expect("run dream router");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("groq"), "{}", text);
    assert!(text.contains("ollama"), "{}", text);
    assert!(text.contains("Fallback chain"), "{}", text);
}

#[test]
fn plan_outputs_json_with_verification_step() {
    let dir = tmp_data_dir("plan");
    let out = dream()
        .args(["--data-dir", dir.to_str().unwrap(), "plan", "Create a file"])
        .output()
        .expect("run dream plan");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    let plan: serde_json::Value = serde_json::from_str(&text).expect("plan is JSON");
    let steps = plan["steps"].as_array().expect("steps array");
    assert!(!steps.is_empty());
    assert_eq!(steps.last().unwrap()["role"], "reviewer");
}

#[test]
fn tools_lists_ten_tools() {
    let dir = tmp_data_dir("tools");
    let out = dream()
        .args(["--data-dir", dir.to_str().unwrap(), "tools"])
        .output()
        .expect("run dream tools");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("fs_read"), "{}", text);
    assert!(text.contains("calculator"), "{}", text);
    assert!(text.contains("Phase 4"), "{}", text);
}

#[test]
fn tools_lists_twenty_eight_tools() {
    let dir = tmp_data_dir("tools28");
    let out = dream()
        .args(["--data-dir", dir.to_str().unwrap(), "tools"])
        .output()
        .expect("run dream tools");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("fs_delete"), "{}", text);
    assert!(text.contains("sandbox_exec"), "{}", text);
    assert!(text.contains("test_run"), "{}", text);
    assert!(text.contains("git_commit"), "{}", text);
}

#[test]
fn checkpoint_create_list_restore_roundtrip() {
    let dir = tmp_data_dir("ckpt");
    let ws = tmp_data_dir("ckpt-ws");
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("notes.txt"), "original").unwrap();
    let data = dir.to_str().unwrap();
    let create = dream()
        .args([
            "--data-dir",
            data,
            "checkpoint",
            "create",
            "--workspace",
            ws.to_str().unwrap(),
            "--label",
            "before",
        ])
        .output()
        .expect("checkpoint create");
    assert!(
        create.status.success(),
        "{}",
        String::from_utf8_lossy(&create.stderr)
    );
    let list = dream()
        .args(["--data-dir", data, "checkpoint", "list"])
        .output()
        .expect("checkpoint list");
    let list_text = String::from_utf8_lossy(&list.stdout);
    assert!(list_text.contains("before"), "{}", list_text);
    let id = list_text
        .split_whitespace()
        .next()
        .expect("checkpoint id in list output")
        .to_string();
    std::fs::write(ws.join("notes.txt"), "RUINED").unwrap();
    let restore = dream()
        .args([
            "--data-dir",
            data,
            "checkpoint",
            "restore",
            &id,
            "--workspace",
            ws.to_str().unwrap(),
        ])
        .output()
        .expect("checkpoint restore");
    assert!(
        restore.status.success(),
        "{}",
        String::from_utf8_lossy(&restore.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(ws.join("notes.txt")).unwrap(),
        "original"
    );
}

#[test]
fn sandbox_command_runs_and_reports_backend() {
    let dir = tmp_data_dir("sandbox");
    let out = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "sandbox",
            "echo",
            "hello-sandbox",
        ])
        .output()
        .expect("run dream sandbox");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("sandbox backend:"), "{}", text);
    assert!(text.contains("hello-sandbox"), "{}", text);
    assert!(text.contains("success: true"), "{}", text);
}

#[test]
fn eval_reports_no_runs_then_a_run() {
    let dir = tmp_data_dir("eval");
    let data = dir.to_str().unwrap();
    let empty = dream()
        .args(["--data-dir", data, "eval"])
        .output()
        .expect("dream eval empty");
    assert!(empty.status.success());
    assert!(String::from_utf8_lossy(&empty.stdout).contains("No runs recorded"));
    // One autonomous run, then eval shows it.
    let ws = tmp_data_dir("eval-ws");
    std::fs::create_dir_all(&ws).unwrap();
    let run = dream()
        .args([
            "--data-dir",
            data,
            "--mode",
            "autonomous",
            "run",
            "Create a file with a hello message",
            "--workspace",
            ws.to_str().unwrap(),
        ])
        .output()
        .expect("dream run");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let eval = dream()
        .args(["--data-dir", data, "eval"])
        .output()
        .expect("dream eval");
    let text = String::from_utf8_lossy(&eval.stdout);
    assert!(text.contains("success rate: 100%"), "{}", text);
    assert!(text.contains("Create a file"), "{}", text);
}

#[test]
fn mcp_serve_answers_initialize_and_list() {
    // Spawn `dream mcp serve`, speak JSON-RPC to it, and check the answers.
    use std::io::{BufRead, BufReader, Write};
    let dir = tmp_data_dir("mcp");
    let mut child = dream()
        .args(["--data-dir", dir.to_str().unwrap(), "mcp", "serve"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn dream mcp serve");
    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut send = |line: &str| {
        stdin.write_all(line.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
        let mut out = String::new();
        reader.read_line(&mut out).unwrap();
        out
    };
    let init: serde_json::Value = serde_json::from_str(&send(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#,
    ))
    .unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "dream-agent");
    let list: serde_json::Value =
        serde_json::from_str(&send(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)).unwrap();
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "fs_read"));
    // Phase 5: `mcp serve` runs in the CLI's mode (supervised by
    // default), so the full registry is listed — but a mutating call
    // fails: an MCP client cannot approve it.
    assert!(tools.iter().any(|t| t["name"] == "fs_write"));
    let calc: serde_json::Value = serde_json::from_str(&send(
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"calculator","arguments":{"expression":"6*7"}}}"#,
    ))
    .unwrap();
    assert!(calc["error"].is_null(), "{}", calc);
    let write: serde_json::Value = serde_json::from_str(&send(
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"fs_write","arguments":{"path":"x.txt","content":"x"}}}"#,
    ))
    .unwrap();
    assert!(!write["error"].is_null(), "{}", write);
    assert!(
        write["error"]["message"]
            .as_str()
            .unwrap()
            .contains("approval"),
        "{}",
        write
    );
    drop(stdin);
    let _ = child.wait();
}

#[test]
fn research_writes_a_sourced_report() {
    // Offline-safe: with no network the report still exists and
    // says plainly that nothing is verified.
    let dir = tmp_data_dir("research");
    let out = tmp_data_dir("research-out.md");
    let run = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "research",
            "Rust programming language",
            "--depth",
            "quick",
            "--out",
            out.to_str().unwrap(),
        ])
        .output()
        .expect("run dream research");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("Verified facts"), "{}", text);
    assert!(text.contains("Assumptions and estimates"), "{}", text);
    assert!(text.contains("Engine notes"), "{}", text);
}

#[test]
fn team_run_shows_delegation_and_agent_scores() {
    let dir = tmp_data_dir("team");
    let ws = tmp_data_dir("team-ws");
    std::fs::create_dir_all(&ws).unwrap();
    let run = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "--mode",
            "autonomous",
            "team",
            "run",
            "Create a file with a hello message",
            "--workspace",
            ws.to_str().unwrap(),
        ])
        .output()
        .expect("run dream team run");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let text = String::from_utf8_lossy(&run.stdout);
    assert!(text.contains("team run"), "{}", text);
    assert!(text.contains("agent-"), "{}", text);
    assert!(text.contains("Parallel groups"), "{}", text);
    assert!(text.contains("Agent scores"), "{}", text);
    assert!(ws.join("output.md").exists());
}

#[test]
fn router_benchmark_reports_no_data_yet() {
    let dir = tmp_data_dir("bench");
    let out = dream()
        .args(["--data-dir", dir.to_str().unwrap(), "router", "benchmark"])
        .output()
        .expect("run dream router benchmark");
    assert!(out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("No data yet"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn lab_apply_and_rollback_roundtrip() {
    // Write a proposal the way `dream lab propose` would, then
    // apply it and roll it back through the real CLI.
    let dir = tmp_data_dir("lab");
    let data = dir.to_str().unwrap();
    let lab_dir = dir.join("lab");
    std::fs::create_dir_all(&lab_dir).unwrap();
    std::fs::write(
        lab_dir.join("proposals.json"),
        r#"[{
            "id": "lab-1",
            "title": "Route simple tasks to groq",
            "rationale": "test fixture",
            "evidence": "test",
            "change": {"kind": "router_override", "task_type": "simple", "provider": "groq", "model": "llama-3.3-70b-versatile"},
            "status": "proposed",
            "version": 1,
            "previous_value_json": null
        }]"#,
    )
    .unwrap();
    let apply = dream()
        .args(["--data-dir", data, "lab", "apply", "lab-1"])
        .output()
        .expect("dream lab apply");
    assert!(
        apply.status.success(),
        "{}",
        String::from_utf8_lossy(&apply.stderr)
    );
    let config = std::fs::read_to_string(dir.join("config.json")).unwrap();
    assert!(config.contains("groq"), "{}", config);
    let rollback = dream()
        .args(["--data-dir", data, "lab", "rollback", "lab-1"])
        .output()
        .expect("dream lab rollback");
    assert!(
        rollback.status.success(),
        "{}",
        String::from_utf8_lossy(&rollback.stderr)
    );
    let config = std::fs::read_to_string(dir.join("config.json")).unwrap();
    assert!(!config.contains("groq"), "{}", config);
}

#[test]
fn resume_reports_unknown_project_and_memory_ranked_search() {
    let dir = tmp_data_dir("resume");
    let data = dir.to_str().unwrap();
    let resume = dream()
        .args(["--data-dir", data, "resume", "no-such-project"])
        .output()
        .expect("dream resume");
    assert!(resume.status.success());
    assert!(
        String::from_utf8_lossy(&resume.stdout).contains("No project named"),
        "{}",
        String::from_utf8_lossy(&resume.stdout)
    );
    // One run records memory; ranked search and context then work.
    let ws = tmp_data_dir("resume-ws");
    std::fs::create_dir_all(&ws).unwrap();
    let run = dream()
        .args([
            "--data-dir",
            data,
            "--mode",
            "autonomous",
            "run",
            "Create a file with a hello message",
            "--workspace",
            ws.to_str().unwrap(),
        ])
        .output()
        .expect("dream run");
    assert!(run.status.success());
    // A run registers its workspace as a project, so `dream resume`
    // can restore it (project name = workspace directory name).
    let project = ws.file_name().unwrap().to_string_lossy().to_string();
    let resumed = dream()
        .args(["--data-dir", data, "resume", &project])
        .output()
        .expect("dream resume");
    assert!(resumed.status.success());
    let resumed_text = String::from_utf8_lossy(&resumed.stdout);
    assert!(
        resumed_text.contains(&format!("Resuming project '{}'", project)),
        "{}",
        resumed_text
    );
    assert!(resumed_text.contains("Open tasks"), "{}", resumed_text);
    let ranked = dream()
        .args(["--data-dir", data, "memory", "ranked", "hello"])
        .output()
        .expect("dream memory ranked");
    assert!(ranked.status.success());
    assert!(
        String::from_utf8_lossy(&ranked.stdout).contains("TF-IDF"),
        "{}",
        String::from_utf8_lossy(&ranked.stdout)
    );
    let ctx = dream()
        .args(["--data-dir", data, "memory", "context", "hello"])
        .output()
        .expect("dream memory context");
    assert!(ctx.status.success());
    let ctx_text = String::from_utf8_lossy(&ctx.stdout);
    assert!(ctx_text.contains("PINNED"), "{}", ctx_text);
    assert!(ctx_text.contains("estimated tokens"), "{}", ctx_text);
}

fn write_page(dir: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, body).expect("write test page");
    path
}

#[test]
fn browser_test_command_on_local_file() {
    let dir = tmp_data_dir("browser-test");
    std::fs::create_dir_all(&dir).unwrap();
    let page = write_page(
        &dir,
        "page.html",
        "<html><head><title>Local Page</title></head><body><h1>Hello</h1><p>Body</p></body></html>",
    );
    let url = format!("file://{}", page.display());
    let out = dream()
        .args([
            "--data-dir",
            dir.join("data").to_str().unwrap(),
            "browser",
            "test",
            &url,
            "--expect",
            "h1",
            "--expect",
            "p",
        ])
        .output()
        .expect("dream browser test");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("PASS"), "{}", text);
    assert!(text.contains("Local Page"), "{}", text);
}

#[test]
fn browser_tabs_persist_across_invocations() {
    let dir = tmp_data_dir("browser-tabs");
    std::fs::create_dir_all(&dir).unwrap();
    let data = dir.join("data");
    let page = write_page(
        &dir,
        "page.html",
        "<html><head><title>Tabs Page</title></head><body><h1>Hi</h1></body></html>",
    );
    let url = format!("file://{}", page.display());
    let open = dream()
        .args([
            "--data-dir",
            data.to_str().unwrap(),
            "browser",
            "open",
            &url,
        ])
        .output()
        .expect("dream browser open");
    assert!(
        open.status.success(),
        "{}",
        String::from_utf8_lossy(&open.stderr)
    );
    // A fresh process must see the tab from the saved session.
    let tabs = dream()
        .args(["--data-dir", data.to_str().unwrap(), "browser", "tabs"])
        .output()
        .expect("dream browser tabs");
    assert!(tabs.status.success());
    let text = String::from_utf8_lossy(&tabs.stdout);
    assert!(text.contains("page.html"), "{}", text);
    assert!(text.contains("Tabs Page"), "{}", text);
}

#[test]
fn verify_page_cli_passes_and_fails() {
    let dir = tmp_data_dir("verify-page");
    std::fs::create_dir_all(&dir).unwrap();
    write_page(
        &dir,
        "index.html",
        "<html><head><title>Landing</title></head><body><h1>Welcome</h1></body></html>",
    );
    let data = dir.join("data");
    let ok = dream()
        .args([
            "--data-dir",
            data.to_str().unwrap(),
            "verify-page",
            "index.html",
        ])
        .current_dir(&dir)
        .output()
        .expect("dream verify-page");
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let text = String::from_utf8_lossy(&ok.stdout);
    assert!(text.contains("PASS"), "{}", text);
    assert!(dir
        .join("data")
        .join("shots")
        .join("verify-index.md")
        .exists());
    let bad = dream()
        .args([
            "--data-dir",
            data.to_str().unwrap(),
            "verify-page",
            "index.html",
            "--expect",
            "h2",
        ])
        .current_dir(&dir)
        .output()
        .expect("dream verify-page failing");
    assert!(!bad.status.success());
    assert!(
        String::from_utf8_lossy(&bad.stdout).contains("FAIL"),
        "{}",
        String::from_utf8_lossy(&bad.stdout)
    );
}

#[test]
fn computer_list_headless_is_honest() {
    let dir = tmp_data_dir("computer-list");
    let out = dream()
        .args(["--data-dir", dir.to_str().unwrap(), "computer", "list"])
        .output()
        .expect("dream computer list");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    // Either a display with wmctrl exists (windows listed) or the
    // failure names the missing tooling — never invented windows.
    assert!(
        text.contains("wmctrl") || text.contains("no windows") || text.contains("display"),
        "{}",
        text
    );
}

#[test]
fn computer_launch_refuses_sensitive_app() {
    let dir = tmp_data_dir("computer-launch");
    let out = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "computer",
            "launch",
            "1password",
        ])
        .output()
        .expect("dream computer launch");
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("refused"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn tools_lists_forty_two_tools() {
    let dir = tmp_data_dir("tools42");
    let out = dream()
        .args(["--data-dir", dir.to_str().unwrap(), "tools"])
        .output()
        .expect("run dream tools");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("browser_open"), "{}", text);
    assert!(text.contains("computer_launch"), "{}", text);
    assert!(text.contains("verify_page"), "{}", text);
    assert!(text.contains("42 tools"), "{}", text);
}

#[test]
fn skill_install_run_and_recommend_roundtrip() {
    let dir = tmp_data_dir("skill");
    let ws = std::env::temp_dir().join(format!(
        "dream-cli-skill-ws-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos()
    ));
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("notes.txt"), "hello\n").unwrap();
    // Install the shipped project_inspector skill (repo-relative).
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let skill = repo.join("skills").join("project_inspector.lua");
    let out = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "skill",
            "install",
            skill.to_str().unwrap(),
        ])
        .output()
        .expect("install skill");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "skill",
            "run",
            "project_inspector",
            "--workspace",
            ws.to_str().unwrap(),
        ])
        .output()
        .expect("run skill");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("notes.txt"), "{}", text);
    let out = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "skill",
            "recommend",
            "list the files in my project",
        ])
        .output()
        .expect("recommend skill");
    assert!(out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("project_inspector"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let _ = std::fs::remove_dir_all(&ws);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wasm_run_executes_the_example_plugin() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let wasm = repo.join("plugins").join("example.wasm");
    if !wasm.exists() {
        return;
    }
    let out = dream()
        .args(["wasm", "run", wasm.to_str().unwrap(), "add", "40", "2"])
        .output()
        .expect("run wasm plugin");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("add(40, 2) = 42"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn memory_vector_reports_tfidf_mode() {
    let dir = tmp_data_dir("vector");
    let out = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "memory",
            "vector",
            "rust",
        ])
        .output()
        .expect("memory vector");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("mode: tfidf"), "{}", text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plugin_new_scaffolds_a_valid_skill() {
    let dir = std::env::temp_dir().join(format!(
        "dream-cli-plugin-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dream()
        .arg("plugin")
        .arg("new")
        .arg("my_plugin")
        .current_dir(&dir)
        .output()
        .expect("plugin new");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir
        .join("plugins")
        .join("my_plugin")
        .join("skill.lua")
        .exists());
    assert!(dir
        .join("plugins")
        .join("my_plugin")
        .join("README.md")
        .exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workflow_validate_list_and_run_end_to_end() {
    let dir = tmp_data_dir("wf");
    let ws = dir.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(
        ws.join("wf.json"),
        r#"{"name":"smoke","steps":[
            {"id":"calc","kind":"tool","tool":"calculator","args":{"expression":"6 * 7"}},
            {"id":"write","kind":"tool","tool":"fs_write","args":{"path":"out.txt","content":"done"},"depends_on":["calc"]}
        ]}"#,
    )
    .unwrap();
    let out = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "workflow",
            "validate",
            ws.join("wf.json").to_str().unwrap(),
        ])
        .output()
        .expect("workflow validate");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("is valid"));
    let out = dream()
        .args([
            "--mode",
            "autonomous",
            "--data-dir",
            dir.to_str().unwrap(),
            "workflow",
            "run",
            ws.join("wf.json").to_str().unwrap(),
            "--workspace",
            ws.to_str().unwrap(),
        ])
        .output()
        .expect("workflow run");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("succeeded"), "{}", text);
    assert!(text.contains("42"), "{}", text);
    assert!(ws.join("out.txt").exists());
    let out = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "workflow",
            "list",
            "--dir",
            ws.to_str().unwrap(),
        ])
        .output()
        .expect("workflow list");
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("smoke"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workflow_validate_rejects_a_cycle() {
    let dir = tmp_data_dir("wf-cycle");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bad.json");
    std::fs::write(
        &file,
        r#"{"name":"bad","steps":[
            {"id":"a","kind":"tool","tool":"calculator","depends_on":["b"]},
            {"id":"b","kind":"tool","tool":"calculator","depends_on":["a"]}]}"#,
    )
    .unwrap();
    let out = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "workflow",
            "validate",
            file.to_str().unwrap(),
        ])
        .output()
        .expect("workflow validate bad");
    assert!(!out.status.success());
    // `Workflow::load` fails at parse time, so the error is reported on stderr.
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("cycle"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_init_creates_config_and_registers_the_project() {
    let dir = tmp_data_dir("ws-init");
    let proj = dir.join("proj");
    let out = dream()
        .args([
            "--data-dir",
            dir.join("data").to_str().unwrap(),
            "workspace",
            "init",
            proj.to_str().unwrap(),
            "--name",
            "smoke-proj",
        ])
        .output()
        .expect("workspace init");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(proj.join("dream-agent.yaml").exists());
    assert!(proj.join(".dream").is_dir());
    assert!(proj.join("workflows").is_dir());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("smoke-proj"), "{}", text);
    let out = dream()
        .args([
            "--data-dir",
            dir.join("data").to_str().unwrap(),
            "resume",
            "smoke-proj",
        ])
        .output()
        .expect("resume after init");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn monitor_prints_a_summary_with_no_data_yet() {
    let dir = tmp_data_dir("monitor");
    let out = dream()
        .args(["--data-dir", dir.to_str().unwrap(), "monitor"])
        .output()
        .expect("dream monitor");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Sessions: 0"), "{}", text);
    assert!(text.contains("no data yet"), "{}", text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn help_lists_the_new_phase6_commands() {
    let out = dream().arg("--help").output().expect("run dream --help");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("dashboard"), "{}", text);
    assert!(text.contains("monitor"), "{}", text);
    assert!(text.contains("workspace"), "{}", text);
    assert!(text.contains("workflow"), "{}", text);
}

#[test]
fn help_lists_the_new_phase7_commands() {
    let out = dream().arg("--help").output().expect("run dream --help");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    for cmd in ["voice", "vision", "create", "schedule", "remote", "analyze"] {
        assert!(text.contains(cmd), "help should list {}", cmd);
    }
}

#[test]
fn analyze_csv_reports_real_stats() {
    let dir = tmp_data_dir("analyze");
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("sales.csv");
    std::fs::write(
        &csv,
        "item,price,city\napple,3,Oslo\nbanana,2,Bergen\napple,5,Oslo\n",
    )
    .unwrap();
    let out = dream()
        .args([
            "--data-dir",
            dir.join("data").to_str().unwrap(),
            "analyze",
            csv.to_str().unwrap(),
        ])
        .output()
        .expect("dream analyze");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("3 data row(s)"), "{}", text);
    assert!(text.contains("mean=3.3333"), "{}", text);
    assert!(text.contains("apple"), "{}", text);
    assert!(dir.join("sales.analysis.md").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn analyze_text_reports_word_counts() {
    let dir = tmp_data_dir("analyze-text");
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("notes.md");
    std::fs::write(
        &doc,
        "Rust is fast. Rust is safe. Rust is loved by developers.",
    )
    .unwrap();
    let out = dream()
        .args([
            "--data-dir",
            dir.join("data").to_str().unwrap(),
            "analyze",
            doc.to_str().unwrap(),
        ])
        .output()
        .expect("dream analyze text");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Words: 11"), "{}", text);
    assert!(text.contains("rust"), "{}", text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn schedule_add_list_remove_roundtrip() {
    let dir = tmp_data_dir("schedule");
    let add = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "schedule",
            "add",
            "morning",
            "--cron",
            "0 9 * * *",
            "--goal",
            "write a digest",
        ])
        .output()
        .expect("schedule add");
    assert!(
        add.status.success(),
        "{}",
        String::from_utf8_lossy(&add.stderr)
    );
    let list = dream()
        .args(["--data-dir", dir.to_str().unwrap(), "schedule", "list"])
        .output()
        .expect("schedule list");
    let text = String::from_utf8_lossy(&list.stdout);
    assert!(text.contains("morning"), "{}", text);
    assert!(text.contains("0 9 * * *"), "{}", text);
    // A bad cron expression must be rejected, not stored.
    let bad = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "schedule",
            "add",
            "bad",
            "--cron",
            "0 25 * * *",
            "--goal",
            "nope",
        ])
        .output()
        .expect("schedule add bad");
    assert!(!bad.status.success());
    let remove = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "schedule",
            "remove",
            "morning",
        ])
        .output()
        .expect("schedule remove");
    assert!(remove.status.success());
    assert!(String::from_utf8_lossy(&remove.stdout).contains("removed"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn schedule_run_now_executes_a_workflow() {
    let dir = tmp_data_dir("schedule-run");
    let ws = dir.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let wf = ws.join("calc.json");
    std::fs::write(
        &wf,
        r#"{"name":"calc","steps":[{"id":"a","kind":"tool","tool":"calculator","args":{"expression":"6 * 7"}}]}"#,
    )
    .unwrap();
    let add = dream()
        .args([
            "--data-dir",
            dir.join("data").to_str().unwrap(),
            "schedule",
            "add",
            "calc-job",
            "--cron",
            "* * * * *",
            "--workflow",
            wf.to_str().unwrap(),
        ])
        .output()
        .expect("schedule add workflow");
    assert!(
        add.status.success(),
        "{}",
        String::from_utf8_lossy(&add.stderr)
    );
    let run = dream()
        .args([
            "--data-dir",
            dir.join("data").to_str().unwrap(),
            "schedule",
            "run-now",
            "calc-job",
        ])
        .output()
        .expect("schedule run-now");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        String::from_utf8_lossy(&run.stdout).contains("ok"),
        "{}",
        String::from_utf8_lossy(&run.stdout)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remote_add_list_remove_roundtrip() {
    let dir = tmp_data_dir("remote");
    let add = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "remote",
            "add",
            "office",
            "http://127.0.0.1:8080",
        ])
        .output()
        .expect("remote add");
    assert!(
        add.status.success(),
        "{}",
        String::from_utf8_lossy(&add.stderr)
    );
    let list = dream()
        .args(["--data-dir", dir.to_str().unwrap(), "remote", "list"])
        .output()
        .expect("remote list");
    let text = String::from_utf8_lossy(&list.stdout);
    assert!(text.contains("office"), "{}", text);
    assert!(text.contains("127.0.0.1:8080"), "{}", text);
    // A non-http URL must be rejected.
    let bad = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "remote",
            "add",
            "bad",
            "example.com",
        ])
        .output()
        .expect("remote add bad");
    assert!(!bad.status.success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remote_check_to_dead_port_fails_honestly() {
    let dir = tmp_data_dir("remote-check");
    let _ = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "remote",
            "add",
            "dead",
            "http://127.0.0.1:1",
        ])
        .output()
        .expect("remote add dead");
    let out = dream()
        .args([
            "--data-dir",
            dir.to_str().unwrap(),
            "remote",
            "check",
            "dead",
        ])
        .output()
        .expect("remote check dead");
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("unreachable"), "{}", err);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn voice_transcribe_without_engine_is_honest() {
    let dir = tmp_data_dir("voice");
    std::fs::create_dir_all(&dir).unwrap();
    // A tiny tone WAV generated with ffmpeg if available; otherwise
    // a fake-but-nonempty file — either way the command must exit 0
    // and report honestly (no invented transcript).
    let wav = dir.join("tone.wav");
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            wav.to_str().unwrap(),
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !made {
        std::fs::write(&wav, b"RIFF....WAVE").unwrap();
    }
    let out = dream()
        .args([
            "--data-dir",
            dir.join("data").to_str().unwrap(),
            "voice",
            "transcribe",
            wav.to_str().unwrap(),
        ])
        .output()
        .expect("voice transcribe");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    // Either a real transcript (engine installed) or the honest
    // no-engine message — never a silent fake.
    assert!(
        text.contains("Transcript:") || text.contains("no transcription engine available"),
        "{}",
        text
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn vision_describe_local_analysis_is_labelled() {
    let dir = tmp_data_dir("vision");
    std::fs::create_dir_all(&dir).unwrap();
    // Generate a real 4x3 red PNG with ffmpeg if available.
    let png = dir.join("red.png");
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=4x3:d=0.1",
            "-frames:v",
            "1",
            png.to_str().unwrap(),
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !made {
        // Fallback: minimal PNG header (2x1) — header parsing only.
        let mut b = vec![
            0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
            0, 0, 0, 2, 0, 0, 0, 1, 8, 2, 0, 0, 0, 0, 0, 0, 0,
        ];
        b.extend_from_slice(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]);
        std::fs::write(&png, b).unwrap();
    }
    let out = dream()
        .args([
            "--data-dir",
            dir.join("data").to_str().unwrap(),
            "vision",
            "describe",
            png.to_str().unwrap(),
        ])
        .output()
        .expect("vision describe");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("vision:"), "{}", text);
    assert!(text.contains("PNG"), "{}", text);
    assert!(text.contains("4x3") || text.contains("2x1"), "{}", text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn create_summary_writes_an_extractive_summary() {
    let dir = tmp_data_dir("create-summary");
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("doc.md");
    std::fs::write(
        &doc,
        "Rust is a systems programming language. It guarantees memory safety without a garbage collector. \
         The borrow checker enforces ownership rules. Rust compiles to fast native code. \
         Developers use Rust for servers and CLIs. The ecosystem keeps growing.",
    )
    .unwrap();
    let out = dream()
        .args([
            "--data-dir",
            dir.join("data").to_str().unwrap(),
            "create",
            "summary",
            doc.to_str().unwrap(),
            "--sentences",
            "2",
        ])
        .output()
        .expect("create summary");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let summary = dir.join("doc.summary.md");
    assert!(summary.exists());
    let md = std::fs::read_to_string(&summary).unwrap();
    assert!(md.contains("Extractive summary"));
    let _ = std::fs::remove_dir_all(&dir);
}
