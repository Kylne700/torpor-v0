use assert_cmd::Command;
use predicates::str::contains;
use torpor::codex::{SupportedCli, codex_command_args, ensure_supported_cli, supported_cli};

#[test]
fn codex_command_args_preserves_user_args() {
    let args = vec!["--model".to_string(), "gpt-5.5".to_string()];

    assert_eq!(codex_command_args(args.clone()), args);
}

#[test]
fn ensure_supported_cli_rejects_unknown_names() {
    let error = ensure_supported_cli("unknown").unwrap_err().to_string();

    assert!(error.contains("unsupported wrapped cli"));
}

#[test]
fn supported_cli_accepts_codex_and_claude_aliases() {
    assert_eq!(supported_cli("codex").unwrap(), SupportedCli::Codex);
    assert_eq!(supported_cli("claude").unwrap(), SupportedCli::Claude);
    assert_eq!(supported_cli("claude-code").unwrap(), SupportedCli::Claude);
}

#[test]
fn run_rejects_unknown_cli_before_interpreting_wrapped_flags() {
    Command::cargo_bin("torpor")
        .unwrap()
        .args(["run", "unknown", "--model", "gpt-5.5"])
        .assert()
        .failure()
        .stderr(contains("unsupported wrapped cli"));
}

#[cfg(unix)]
#[test]
fn run_codex_records_transcript_for_wrapped_session() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let bin_dir = tempfile::tempdir().unwrap();
    let fake_codex = bin_dir.path().join("codex");
    fs::write(
        &fake_codex,
        "#!/bin/sh\nprintf 'fake codex output\\n'\nexit 7\n",
    )
    .unwrap();
    let mut permissions = fs::metadata(&fake_codex).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&fake_codex, permissions).unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    let old_path = std::env::var_os("PATH").unwrap_or_default();
    let new_path = format!(
        "{}:{}",
        bin_dir.path().display(),
        old_path.to_string_lossy()
    );
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .env("PATH", new_path)
        .args(["run", "codex", "--fake"])
        .assert()
        .code(7)
        .stdout(contains("fake codex output"));

    let sessions_dir = dir.path().join(".torpor/timelines/main/sessions");
    let sessions: Vec<_> = fs::read_dir(sessions_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(sessions.len(), 1);

    let transcript = fs::read_to_string(&sessions[0]).unwrap();
    assert!(transcript.contains(r#""type":"session_started""#));
    assert!(transcript.contains(r#""type":"output""#));
    assert!(transcript.contains("fake codex output"));
    assert!(transcript.contains(r#""type":"session_finished""#));
    assert!(transcript.contains(r#""exit_code":7"#));
}

#[cfg(unix)]
#[test]
fn run_claude_records_transcript_for_wrapped_session() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let bin_dir = tempfile::tempdir().unwrap();
    let fake_claude = bin_dir.path().join("claude");
    fs::write(
        &fake_claude,
        "#!/bin/sh\nprintf 'fake claude output\\n'\nexit 9\n",
    )
    .unwrap();
    let mut permissions = fs::metadata(&fake_claude).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&fake_claude, permissions).unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    let old_path = std::env::var_os("PATH").unwrap_or_default();
    let new_path = format!(
        "{}:{}",
        bin_dir.path().display(),
        old_path.to_string_lossy()
    );
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .env("PATH", new_path)
        .args(["run", "claude-code", "--fake"])
        .assert()
        .code(9)
        .stdout(contains("fake claude output"));

    let sessions_dir = dir.path().join(".torpor/timelines/main/sessions");
    let sessions: Vec<_> = fs::read_dir(sessions_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(sessions.len(), 1);

    let transcript = fs::read_to_string(&sessions[0]).unwrap();
    assert!(transcript.contains(r#""type":"session_started""#));
    assert!(transcript.contains(r#""cli":"claude""#));
    assert!(transcript.contains(r#""type":"output""#));
    assert!(transcript.contains("fake claude output"));
    assert!(transcript.contains(r#""type":"session_finished""#));
    assert!(transcript.contains(r#""exit_code":9"#));
}
