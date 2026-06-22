use assert_cmd::Command;
use predicates::str::contains;
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command as ProcessCommand, Stdio};
use tempfile::tempdir;

#[test]
fn help_mentions_core_commands() {
    let mut cmd = Command::cargo_bin("torpor").unwrap();
    cmd.arg("--help")
        .assert()
        .success()
        .stdout(contains("setup"))
        .stdout(contains("doctor"))
        .stdout(contains("Diagnose setup, storage paths, and next steps"))
        .stdout(contains("run"))
        .stdout(contains("travel"))
        .stdout(contains(
            "Restore a checkpoint and continue on a new branch",
        ))
        .stdout(contains("zero"))
        .stdout(contains("reveal"))
        .stdout(contains("analyze"))
        .stdout(contains("file-history"))
        .stdout(contains("verify"));
}

#[test]
fn doctor_before_setup_points_to_setup() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("doctor")
        .assert()
        .success()
        .stdout(contains("config: missing"))
        .stdout(contains("active: false"))
        .stdout(contains("next: run `torpor setup`"));
}

#[test]
fn doctor_after_setup_reports_first_run_state() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["setup", "--mode", "hybrid"])
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("doctor")
        .assert()
        .success()
        .stdout(contains("config: present"))
        .stdout(contains("active: true"))
        .stdout(contains("checkpoint mode: hybrid"))
        .stdout(contains("storage format: v2"))
        .stdout(contains("object packs: ok"))
        .stdout(contains("next: run `torpor save \"safe checkpoint\"`"));
}

#[test]
fn mcp_server_lists_torpor_tools() {
    let dir = tempdir().unwrap();
    let mut mcp = McpProcess::spawn(dir.path());

    mcp.initialize();
    let response = mcp.request(2, "tools/list", json!({}));

    let tools = response["result"]["tools"].as_array().unwrap();
    let tool_names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();

    assert!(tool_names.contains(&"torpor_status"));
    assert!(tool_names.contains(&"torpor_save_checkpoint"));
    assert!(tool_names.contains(&"torpor_task_finished"));
    assert!(tool_names.contains(&"torpor_list_branches"));
    assert!(tool_names.contains(&"torpor_list_checkpoints"));
    assert!(tool_names.contains(&"torpor_verify"));
    assert!(tool_names.contains(&"torpor_reveal"));
    assert!(tool_names.contains(&"torpor_travel"));
    assert!(tool_names.contains(&"torpor_analyze"));
    assert!(tool_names.contains(&"torpor_file_history"));
}

#[test]
fn mcp_status_tool_reports_active_branch() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    let mut mcp = McpProcess::spawn(dir.path());
    mcp.initialize();

    let response = mcp.request(
        2,
        "tools/call",
        json!({
            "name": "torpor_status",
            "arguments": {}
        }),
    );

    assert!(
        response.to_string().contains("active branch: main"),
        "unexpected MCP status response: {response}"
    );
    assert!(
        response.to_string().contains("checkpoint mode: hybrid"),
        "unexpected MCP status response: {response}"
    );
}

#[test]
fn mcp_checkpoint_tools_save_list_verify_and_reveal() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();
    fs::write(dir.path().join("story.txt"), "safe").unwrap();

    let mut mcp = McpProcess::spawn(dir.path());
    mcp.initialize();

    let save = mcp.request(
        2,
        "tools/call",
        json!({
            "name": "torpor_save_checkpoint",
            "arguments": {
                "priority": 5,
                "message": "safe"
            }
        }),
    );
    assert!(
        save.to_string()
            .contains("checkpoint saved: main/main-0001"),
        "unexpected save response: {save}"
    );

    let list = mcp.request(
        3,
        "tools/call",
        json!({
            "name": "torpor_list_checkpoints",
            "arguments": {}
        }),
    );
    assert!(
        list.to_string().contains("main-0001"),
        "unexpected checkpoint list response: {list}"
    );

    let verify = mcp.request(
        4,
        "tools/call",
        json!({
            "name": "torpor_verify",
            "arguments": {}
        }),
    );
    assert!(
        verify
            .to_string()
            .contains("verification passed: 1 checkpoint"),
        "unexpected verify response: {verify}"
    );

    let reveal = mcp.request(
        5,
        "tools/call",
        json!({
            "name": "torpor_reveal",
            "arguments": {}
        }),
    );
    assert!(
        reveal.to_string().contains("known checkpoints: 1"),
        "unexpected reveal response: {reveal}"
    );
}

#[test]
fn mcp_task_finished_saves_default_priority_checkpoint() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();
    fs::write(dir.path().join("story.txt"), "finished").unwrap();

    let mut mcp = McpProcess::spawn(dir.path());
    mcp.initialize();

    let finish = mcp.request(
        2,
        "tools/call",
        json!({
            "name": "torpor_task_finished",
            "arguments": {}
        }),
    );
    assert!(
        finish
            .to_string()
            .contains("task finished checkpoint saved: main/main-0001"),
        "unexpected task finished response: {finish}"
    );
    assert!(
        finish.to_string().contains("priority: 5"),
        "unexpected task finished response: {finish}"
    );
    assert!(
        dir.path()
            .join(".torpor/objects/packs")
            .read_dir()
            .unwrap()
            .any(|entry| entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".pack.zst")),
        "default task-finished checkpoint should use V2 chunk packs"
    );
    assert!(
        !dir.path()
            .join(".torpor/timelines/main/backups/main-0001/workspace.tar.zst")
            .exists(),
        "normal V2 task-finished checkpoint should not write a duplicate workspace archive"
    );

    let list = mcp.request(
        3,
        "tools/call",
        json!({
            "name": "torpor_list_checkpoints",
            "arguments": {}
        }),
    );
    assert!(
        list.to_string().contains("main-0001"),
        "unexpected checkpoint list response: {list}"
    );

    let verify = mcp.request(
        4,
        "tools/call",
        json!({
            "name": "torpor_verify",
            "arguments": {}
        }),
    );
    assert!(
        verify
            .to_string()
            .contains("verification passed: 1 checkpoint"),
        "unexpected verify response: {verify}"
    );
}

#[test]
fn mcp_task_finished_respects_manual_mode_without_saving() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["setup", "--mode", "manual"])
        .assert()
        .success();
    fs::write(dir.path().join("story.txt"), "finished").unwrap();

    let mut mcp = McpProcess::spawn(dir.path());
    mcp.initialize();

    let finish = mcp.request(
        2,
        "tools/call",
        json!({
            "name": "torpor_task_finished",
            "arguments": {}
        }),
    );
    assert!(
        finish.to_string().contains("manual mode"),
        "unexpected task finished response: {finish}"
    );

    let list = mcp.request(
        3,
        "tools/call",
        json!({
            "name": "torpor_list_checkpoints",
            "arguments": {}
        }),
    );
    assert!(
        list.to_string().contains("(none)"),
        "unexpected checkpoint list response: {list}"
    );
}

#[test]
fn on_creates_torpor_layout_and_status_reports_active() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success()
        .stdout(contains("Torpor activated"));

    assert!(dir.path().join(".torpor/config.toml").is_file());
    assert!(dir.path().join(".torpor/graph/events.jsonl").is_file());
    assert!(dir.path().join(".torpor/graph/timelines.jsonl").is_file());
    assert!(dir.path().join(".torpor/graph/metadata-redundant").is_dir());
    assert!(dir.path().join(".torpor/objects/chunks").is_dir());
    assert!(dir.path().join(".torpor/objects/packs").is_dir());
    assert!(dir.path().join(".torpor/objects/indexes").is_dir());
    assert!(dir.path().join(".torpor/timelines/main").is_dir());
    assert!(dir.path().join(".torpor/timelines/main/changes").is_dir());
    assert!(dir.path().join(".torpor/timelines/main/backups").is_dir());
    assert!(dir.path().join(".torpor/timelines/main/sessions").is_dir());
    assert!(dir.path().join(".torpor/timelines/main/summaries").is_dir());

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("status")
        .assert()
        .success()
        .stdout(contains("active branch: main"));
}

#[test]
fn commands_from_subdirectory_discover_project_root() {
    let dir = tempdir().unwrap();
    let nested = dir.path().join("a/b/c");
    fs::create_dir_all(&nested).unwrap();
    fs::write(dir.path().join("root.txt"), "root file").unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(&nested)
        .arg("status")
        .assert()
        .success()
        .stdout(contains("active branch: main"));

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(&nested)
        .args(["save", "subdir save"])
        .assert()
        .success()
        .stdout(contains("checkpoint saved: main-0001"));

    assert!(
        dir.path()
            .join(".torpor/timelines/main/backups/main-0001/manifest.json")
            .is_file()
    );
}

#[test]
fn pin_archive_command_writes_checkpoint_archive() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();
    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "safe"])
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args([
            "pin-archive",
            "--branch",
            "main",
            "--checkpoint",
            "main-0001",
        ])
        .assert()
        .success()
        .stdout(contains("archive pinned: main/main-0001/workspace.tar.zst"));

    assert!(
        dir.path()
            .join(".torpor/timelines/main/backups/main-0001/workspace.tar.zst")
            .is_file()
    );
}

#[test]
fn export_command_writes_external_archive_without_pinning() {
    let dir = tempdir().unwrap();
    let export_path = dir.path().join("portable.tar.zst");

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();
    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "safe"])
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args([
            "export",
            "--branch",
            "main",
            "--checkpoint",
            "main-0001",
            "--archive",
            export_path.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(contains("archive exported:"));

    assert!(export_path.is_file());
    assert!(
        !dir.path()
            .join(".torpor/timelines/main/backups/main-0001/workspace.tar.zst")
            .exists()
    );
}

#[test]
fn zero_create_writes_checkpoint_backed_metadata_without_default_archive() {
    let dir = tempdir().unwrap();

    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["zero", "create"])
        .assert()
        .success()
        .stdout(contains("zero baseline created: zero-0001"))
        .stdout(contains("source checkpoint: main/main-0001"));

    let zero_manifest: Value = serde_json::from_str(
        &fs::read_to_string(dir.path().join(".torpor/zero/manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(zero_manifest["zero_id"], "zero-0001");
    assert_eq!(zero_manifest["source_branch"], "main");
    assert_eq!(zero_manifest["source_checkpoint"], "main-0001");
    assert_eq!(zero_manifest["file_count"], 1);
    assert_eq!(zero_manifest["logical_size"], 4);
    assert!(zero_manifest["merkle_root"].as_str().unwrap().len() == 64);
    assert!(
        zero_manifest["checkpoint_manifest_hash"]
            .as_str()
            .unwrap()
            .len()
            == 64
    );
    assert!(zero_manifest["zero_manifest_hash"].as_str().unwrap().len() == 64);

    assert!(dir.path().join(".torpor/zero/merkle.json").is_file());
    assert!(dir.path().join(".torpor/zero/summary.md").is_file());
    assert!(
        dir.path()
            .join(".torpor/timelines/main/backups/main-0001/manifest.json")
            .is_file()
    );
    assert!(
        !dir.path()
            .join(".torpor/timelines/main/backups/main-0001/workspace.tar.zst")
            .exists(),
        "zero should use V2 checkpoint storage without pinning a portable archive by default"
    );

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["zero", "status"])
        .assert()
        .success()
        .stdout(contains("zero id: zero-0001"))
        .stdout(contains("source checkpoint: main/main-0001"))
        .stdout(contains("status: verified"));
}

#[test]
fn verify_rejects_corrupt_zero_metadata() {
    let dir = tempdir().unwrap();

    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["zero", "create"])
        .assert()
        .success();

    let zero_path = dir.path().join(".torpor/zero/manifest.json");
    let mut zero_manifest: Value =
        serde_json::from_str(&fs::read_to_string(&zero_path).unwrap()).unwrap();
    zero_manifest["source_checkpoint"] = json!("main-9999");
    fs::write(
        &zero_path,
        serde_json::to_string_pretty(&zero_manifest).unwrap(),
    )
    .unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("verify")
        .assert()
        .failure()
        .stderr(contains("zero manifest hash mismatch"));
}

#[test]
fn zero_verify_survives_pinning_archive_on_source_checkpoint() {
    let dir = tempdir().unwrap();

    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["zero", "create"])
        .assert()
        .success();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args([
            "pin-archive",
            "--branch",
            "main",
            "--checkpoint",
            "main-0001",
        ])
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("verify")
        .assert()
        .success()
        .stdout(contains("verification passed: 1 checkpoint"));
}

#[test]
fn setup_activates_project_and_writes_simple_mode_config() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["setup", "--mode", "automatic"])
        .assert()
        .success()
        .stdout(contains("Torpor setup complete"))
        .stdout(contains("mode: automatic"))
        .stdout(contains("auto checkpoint priority: 5"));

    let config = fs::read_to_string(dir.path().join(".torpor/config.toml")).unwrap();
    assert!(config.contains("active = true"));
    assert!(config.contains(r#"checkpoint_mode = "automatic""#));
    assert!(config.contains("auto_checkpoint_priority = 5"));
    assert!(config.contains("compression_enabled = true"));
    assert!(config.contains(r#"storage_profile = "maxsafe""#));
    assert!(config.contains("storage_format_version = 2"));
}

#[test]
fn storage_report_shows_profile_and_payload_skeleton() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["storage", "report"])
        .assert()
        .success()
        .stdout(contains("storage profile: maxsafe"))
        .stdout(contains("storage format version: 2"))
        .stdout(contains("payload accounting: phase 1 skeleton"));

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["storage", "stats"])
        .assert()
        .success()
        .stdout(contains("storage profile: maxsafe"))
        .stdout(contains("storage format version: 2"))
        .stdout(contains("payload accounting: phase 1 skeleton"));
}

#[test]
fn off_marks_project_inactive_without_deleting_history() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("off")
        .assert()
        .success();

    let config = fs::read_to_string(dir.path().join(".torpor/config.toml")).unwrap();
    assert!(config.contains("active = false"));
    assert!(dir.path().join(".torpor/graph/events.jsonl").is_file());
}

#[test]
fn on_after_off_preserves_existing_config_values() {
    let dir = tempdir().unwrap();
    let config_path = dir.path().join(".torpor/config.toml");

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    fs::write(
        &config_path,
        r#"active = true
active_branch = "feature"
escape_checkpoint_priority = 3
compression_enabled = false
"#,
    )
    .unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("off")
        .assert()
        .success();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    let config = fs::read_to_string(config_path).unwrap();
    assert!(config.contains("active = true"));
    assert!(config.contains(r#"active_branch = "feature""#));
    assert!(config.contains("compression_enabled = false"));
    assert!(config.contains("escape_checkpoint_priority = 3"));
}

#[test]
fn status_before_on_reports_project_inactive() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("status")
        .assert()
        .failure()
        .stderr(contains("project is not activated"));
}

struct McpProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl McpProcess {
    fn spawn(current_dir: &std::path::Path) -> Self {
        let mut child = ProcessCommand::new(assert_cmd::cargo::cargo_bin("torpor"))
            .current_dir(current_dir)
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
        }
    }

    fn initialize(&mut self) {
        self.request(
            1,
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {
                    "name": "torpor-test",
                    "version": "0.1.0"
                }
            }),
        );
        self.notify("notifications/initialized", json!({}));
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        let message = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
        self.read_response(id)
    }

    fn notify(&mut self, method: &str, params: Value) {
        let message = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params
        });
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn read_response(&mut self, id: u64) -> Value {
        let mut line = String::new();
        loop {
            line.clear();
            let read = self.stdout.read_line(&mut line).unwrap();
            assert!(read > 0, "MCP process closed before response id {id}");
            let response: Value = serde_json::from_str(line.trim()).unwrap();
            if response["id"] == json!(id) {
                return response;
            }
        }
    }
}

impl Drop for McpProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
