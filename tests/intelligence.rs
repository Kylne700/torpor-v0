use assert_cmd::Command;
use predicates::str::contains;
use serde_json::Value;
use std::fs;
use tempfile::tempdir;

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
