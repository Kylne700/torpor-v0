use assert_cmd::Command;
use predicates::str::contains;
use serde_json::Value;
use std::fs;
use tempfile::tempdir;
use torpor::TorporError;
use torpor::intelligence::{
    ObservationKind, append_observation, read_observations, rebuild_index, write_latest_report,
};
use torpor::project::Project;
use torpor::types::{BranchId, CheckpointId};

#[test]
fn activation_creates_intelligence_store() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    assert!(dir.path().join(".torpor/intelligence").is_dir());
    assert!(
        dir.path()
            .join(".torpor/intelligence/observations.jsonl")
            .is_file()
    );
    assert!(dir.path().join(".torpor/intelligence/index.json").is_file());
    assert!(dir.path().join(".torpor/intelligence/latest.md").is_file());

    let index: Value = serde_json::from_str(
        &fs::read_to_string(dir.path().join(".torpor/intelligence/index.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(index["v"], 1);
}

#[test]
fn checkpoint_writes_compact_observations_without_unchanged_files() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    fs::write(dir.path().join("stable.txt"), "stable").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "first"])
        .assert()
        .success();

    fs::write(dir.path().join("a.txt"), "beta").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "second"])
        .assert()
        .success();

    let observations =
        fs::read_to_string(dir.path().join(".torpor/intelligence/observations.jsonl")).unwrap();
    assert!(observations.contains("\"t\":\"checkpoint\""));
    assert!(observations.contains("\"t\":\"file_changed\""));
    assert!(observations.contains("\"path\":\"a.txt\""));
    assert!(
        !observations
            .contains("\"path\":\"stable.txt\",\"from\":\"main-0001\",\"to\":\"main-0002\"")
    );
}

#[test]
fn checkpoint_rebuilds_file_and_checkpoint_indexes() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "alpha"])
        .assert()
        .success();

    fs::write(dir.path().join("a.txt"), "beta").unwrap();
    fs::write(dir.path().join("b.txt"), "bravo").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "beta"])
        .assert()
        .success();

    let index: Value = serde_json::from_str(
        &fs::read_to_string(dir.path().join(".torpor/intelligence/index.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(index["files"]["a.txt"]["changes"], 2);
    assert_eq!(index["files"]["b.txt"]["changes"], 1);
    assert!(
        index["checkpoints"]["main-0002"]["changed_paths"]
            .as_array()
            .unwrap()
            .iter()
            .any(|path| path == "a.txt")
    );
}

#[test]
fn verify_rejects_corrupt_intelligence_jsonl() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    fs::write(
        dir.path().join(".torpor/intelligence/observations.jsonl"),
        "{not json}\n",
    )
    .unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("verify")
        .assert()
        .failure()
        .stderr(contains("corrupt intelligence observation"));
}

#[test]
fn verify_rejects_missing_intelligence_store() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    fs::remove_dir_all(dir.path().join(".torpor/intelligence")).unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("verify")
        .assert()
        .failure()
        .stderr(contains("missing intelligence store"));
}

#[test]
fn verify_rejects_missing_intelligence_observations_log() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    fs::remove_file(dir.path().join(".torpor/intelligence/observations.jsonl")).unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("verify")
        .assert()
        .failure()
        .stderr(contains("missing intelligence observations"));
}

#[test]
fn verify_rejects_missing_checkpoint_anchor_in_file_observation() {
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

    fs::write(
        dir.path().join(".torpor/intelligence/observations.jsonl"),
        r#"{"v":1,"ts":"2026-06-22T00:00:00Z","t":"file_created","path":"story.txt","at":"main-9999","hash":"abc123"}"#,
    )
    .unwrap();
    rewrite_intelligence_derivatives(dir.path());

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("verify")
        .assert()
        .failure()
        .stderr(contains("missing intelligence checkpoint anchor"));
}

#[test]
fn verify_rejects_windows_absolute_file_observation_path() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    fs::write(
        dir.path().join(".torpor/intelligence/observations.jsonl"),
        r#"{"v":1,"ts":"2026-06-22T00:00:00Z","t":"file_created","path":"C:/project/story.txt","at":"main-0001","hash":"abc123"}"#,
    )
    .unwrap();
    fs::write(
        dir.path().join(".torpor/intelligence/index.json"),
        r#"{"v":1,"files":{"C:/project/story.txt":{"checkpoints":["main-0001"],"changes":1,"risk":0}},"checkpoints":{"main-0001":{"changed_paths":["C:/project/story.txt"],"risk_paths":[]}},"branches":{},"risks":[]}"#,
    )
    .unwrap();
    fs::write(
        dir.path().join(".torpor/intelligence/latest.md"),
        "# Torpor Intelligence Report\n\nKnown files: 1\nKnown checkpoints: 1\nKnown branches: 0\n\nMost connected files:\n- C:/project/story.txt (changes: 1, risk: 0)",
    )
    .unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("verify")
        .assert()
        .failure()
        .stderr(contains("unsafe intelligence file path"));
}

#[test]
fn verify_rejects_stale_latest_report() {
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

    fs::write(
        dir.path().join(".torpor/intelligence/latest.md"),
        "# Torpor Intelligence Report\n\nKnown files: 999\n",
    )
    .unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("verify")
        .assert()
        .failure()
        .stderr(contains(
            "intelligence latest report does not match rebuilt observations",
        ));
}

#[test]
fn append_accepts_checkpoint_risk_anchors() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    let project = Project::at(dir.path());
    for anchor in ["main-0001", "main/main-0001"] {
        append_observation(
            &project,
            ObservationKind::Risk {
                path: "src/lib.rs".to_string(),
                why: "compact reason".to_string(),
                score: 3,
                anchor: Some(anchor.to_string()),
            },
        )
        .unwrap();
    }
    assert_eq!(read_observations(&project).unwrap().len(), 2);
}

#[test]
fn append_rejects_invalid_risk_anchor() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    let project = Project::at(dir.path());
    let invalid_anchors = vec![
        String::new(),
        "a".repeat(129),
        "main\nmain-0001".to_string(),
        "/main-0001".to_string(),
        "C:/main-0001".to_string(),
        "../main-0001".to_string(),
        ".torpor/main-0001".to_string(),
        ".git/main-0001".to_string(),
        "main/./main-0001".to_string(),
        "main//main-0001".to_string(),
        "main/main-0001/".to_string(),
    ];

    for anchor in invalid_anchors {
        assert_integrity_error(
            append_observation(
                &project,
                ObservationKind::Risk {
                    path: "src/lib.rs".to_string(),
                    why: "compact reason".to_string(),
                    score: 3,
                    anchor: Some(anchor),
                },
            ),
            "invalid intelligence risk anchor",
        );
    }
}

#[test]
fn append_rejects_multiline_observation_payload() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    assert_integrity_error(
        append_observation(
            &Project::at(dir.path()),
            ObservationKind::Checkpoint {
                branch: BranchId::new("main"),
                id: CheckpointId::new("main-0001"),
                parent: None,
                msg: "line one\nline two".to_string(),
                event: None,
            },
        ),
        "invalid intelligence checkpoint message",
    );
}

#[test]
fn append_rejects_oversized_observation_payload() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    let oversized_hash = "a".repeat(129);
    assert_integrity_error(
        append_observation(
            &Project::at(dir.path()),
            ObservationKind::FileChanged {
                path: "src/lib.rs".to_string(),
                from: CheckpointId::new("main-0001"),
                to: CheckpointId::new("main-0002"),
                old: "abc123".to_string(),
                new: oversized_hash,
            },
        ),
        "invalid intelligence file hash",
    );
}

#[test]
fn append_rejects_other_multiline_and_oversized_payloads() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    let project = Project::at(dir.path());
    assert_integrity_error(
        append_observation(
            &project,
            ObservationKind::Risk {
                path: "src/lib.rs".to_string(),
                why: "line one\nline two".to_string(),
                score: 3,
                anchor: Some("main-0001".to_string()),
            },
        ),
        "invalid intelligence risk reason",
    );
    assert_integrity_error(
        append_observation(
            &project,
            ObservationKind::Travel {
                from: "main-0001".to_string(),
                to: "main-0002".to_string(),
                escape: "x".repeat(129),
                branch: BranchId::new("main"),
            },
        ),
        "invalid intelligence travel checkpoint",
    );
    assert_integrity_error(
        append_observation(
            &project,
            ObservationKind::Transcript {
                branch: BranchId::new("main"),
                path: "a".repeat(257),
            },
        ),
        "invalid intelligence path",
    );
}

#[test]
fn travel_records_escape_and_continuation_observations() {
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

    fs::write(dir.path().join("story.txt"), "broken").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "broken"])
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["travel", "--branch", "main", "--checkpoint", "main-0001"])
        .assert()
        .success();

    let observations =
        fs::read_to_string(dir.path().join(".torpor/intelligence/observations.jsonl")).unwrap();
    assert!(observations.contains("\"t\":\"travel\""));
    assert!(observations.contains("\"from\":\"main/main-0002\""));
    assert!(observations.contains("\"to\":\"main/main-0001\""));
    assert!(observations.contains("\"escape\":\"main/main-0003\""));
    assert!(observations.contains("\"t\":\"risk\""));
    assert!(observations.contains("\"path\":\"story.txt\""));
    assert!(observations.contains("\"why\":\"changed_before_escape\""));
}

#[test]
fn archive_and_reveal_write_observations() {
    let dir = tempdir().unwrap();
    let archive_path = dir.path().join("portable.tar.zst");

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
            archive_path.to_str().unwrap(),
        ])
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["reveal", "--level", "3"])
        .assert()
        .success();

    let observations =
        fs::read_to_string(dir.path().join(".torpor/intelligence/observations.jsonl")).unwrap();
    assert!(observations.contains("\"t\":\"archive_pinned\""));
    assert!(observations.contains("\"t\":\"archive_exported\""));
    assert!(observations.contains("\"archive\":\"portable.tar.zst\""));
    assert!(observations.contains("\"t\":\"reveal\""));
}

#[test]
fn verify_validates_intelligence_without_appending_observations() {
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

    let observations_path = dir.path().join(".torpor/intelligence/observations.jsonl");
    let before = fs::read_to_string(&observations_path).unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("verify")
        .assert()
        .success();
    let after = fs::read_to_string(observations_path).unwrap();

    assert_eq!(after, before);
}

#[test]
fn analyze_prints_connected_dot_summary() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    fs::write(dir.path().join("src.txt"), "one").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "one"])
        .assert()
        .success();

    fs::write(dir.path().join("src.txt"), "two").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "two"])
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("analyze")
        .assert()
        .success()
        .stdout(contains("Torpor Intelligence Analysis"))
        .stdout(contains("Most connected files"))
        .stdout(contains("src.txt"));
}

#[test]
fn file_history_prints_path_history() {
    let dir = tempdir().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("on")
        .assert()
        .success();

    fs::write(dir.path().join("src.txt"), "one").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "one"])
        .assert()
        .success();

    fs::write(dir.path().join("src.txt"), "two").unwrap();
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["save", "two"])
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["file-history", "src.txt"])
        .assert()
        .success()
        .stdout(contains("File history: src.txt"))
        .stdout(contains("main-0001"))
        .stdout(contains("main-0002"));
}

fn assert_integrity_error<T>(result: torpor::Result<T>, expected: &str) {
    match result {
        Err(TorporError::Integrity(message)) => assert!(
            message.contains(expected),
            "expected {message:?} to contain {expected:?}"
        ),
        Ok(_) => panic!("expected integrity error containing {expected:?}, got success"),
        Err(error) => panic!("expected integrity error containing {expected:?}, got {error:?}"),
    }
}

fn rewrite_intelligence_derivatives(root: &std::path::Path) {
    let project = Project::at(root);
    let index = rebuild_index(&project).unwrap();
    fs::write(
        root.join(".torpor/intelligence/index.json"),
        serde_json::to_string_pretty(&index).unwrap(),
    )
    .unwrap();
    write_latest_report(&project, &index).unwrap();
}
