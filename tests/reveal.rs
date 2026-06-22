use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use std::fs;
use tempfile::tempdir;

#[test]
fn reveal_reports_full_recovery_evidence_for_active_project() {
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
        .args(["save", "alpha checkpoint"])
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("reveal")
        .assert()
        .success()
        .stdout(contains("Recovery evidence"))
        .stdout(contains("active branch"))
        .stdout(contains("guidance: verify listed manifests"))
        .stdout(contains("guidance: compare branch graph events"))
        .stdout(contains("guidance: preserve .torpor"));
}

#[test]
fn reveal_lists_checkpoint_ids() {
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
        .args(["save", "alpha checkpoint"])
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("reveal")
        .assert()
        .success()
        .stdout(contains("known checkpoints: 1"))
        .stdout(contains("main-0001"));
}

#[test]
fn reveal_includes_intelligence_summary_at_level_two() {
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
        .args(["save", "alpha checkpoint"])
        .assert()
        .success();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["reveal", "--level", "2"])
        .assert()
        .success()
        .stdout(contains("intelligence files: 1"))
        .stdout(contains("intelligence risks: 0"));
}

#[test]
fn reveal_still_reports_recovery_evidence_when_intelligence_store_is_missing() {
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
        .args(["save", "alpha checkpoint"])
        .assert()
        .success();

    fs::remove_dir_all(dir.path().join(".torpor/intelligence")).unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["reveal", "--level", "3"])
        .assert()
        .success()
        .stdout(contains("Recovery evidence level 3"))
        .stdout(contains("known checkpoints: 1"))
        .stdout(contains("intelligence unavailable:"));
}

#[test]
fn reveal_level_one_keeps_the_advanced_compact_view() {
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
        .args(["reveal", "--level", "1"])
        .assert()
        .success()
        .stdout(contains("Recovery evidence level 1"))
        .stdout(predicates::str::is_match("checkpoint ids:").unwrap().not())
        .stdout(
            predicates::str::is_match("guidance: preserve")
                .unwrap()
                .not(),
        );
}

#[test]
fn reveal_rejects_level_outside_recovery_range() {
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
        .args(["reveal", "--level", "0"])
        .assert()
        .failure()
        .stderr(contains("invalid reveal level 0"));
}
