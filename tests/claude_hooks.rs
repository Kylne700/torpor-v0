use std::fs;

use assert_cmd::Command;
use predicates::str::contains;

#[test]
fn claude_stop_hook_blocks_dirty_workspace_until_checkpointed() {
    let dir = tempfile::tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["setup", "--mode", "hybrid"])
        .assert()
        .success();
    fs::write(dir.path().join("plain_task.txt"), "plain task").unwrap();

    hook(
        dir.path(),
        "claude-hook-mark-dirty",
        r#"{"session_id":"s-1"}"#,
    )
    .success()
    .stdout(contains(r#""continue":true"#));

    hook(
        dir.path(),
        "claude-hook-stop",
        r#"{"session_id":"s-1","stop_hook_active":false}"#,
    )
    .success()
    .stdout(contains(r#""decision":"block""#))
    .stdout(contains("task-finished"));

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "plain task checkpoint"])
        .assert()
        .success();

    hook(
        dir.path(),
        "claude-hook-stop",
        r#"{"session_id":"s-1","stop_hook_active":false}"#,
    )
    .success()
    .stdout(contains(r#""continue":true"#));
}

#[test]
fn claude_stop_hook_does_not_block_manual_mode() {
    let dir = tempfile::tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["setup", "--mode", "manual"])
        .assert()
        .success();
    fs::write(dir.path().join("manual.txt"), "manual").unwrap();

    hook(
        dir.path(),
        "claude-hook-mark-dirty",
        r#"{"session_id":"s-2"}"#,
    )
    .success();
    hook(
        dir.path(),
        "claude-hook-stop",
        r#"{"session_id":"s-2","stop_hook_active":false}"#,
    )
    .success()
    .stdout(contains(r#""continue":true"#));
}

fn hook(path: &std::path::Path, command: &str, input: &str) -> assert_cmd::assert::Assert {
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(path)
        .arg(command)
        .write_stdin(input)
        .assert()
}
