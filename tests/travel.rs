use std::fs;

use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use tempfile::tempdir;
use torpor::TorporError;
use torpor::branches::list_branch_names;
use torpor::checkpoints::{create_checkpoint, list_checkpoint_ids, verify_project};
use torpor::project::Project;
use torpor::restore::travel_to_checkpoint;
use torpor::types::BranchId;

#[test]
fn cli_lists_branches_and_checkpoints() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();

    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    create_checkpoint(&project, "safe").unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("branches")
        .assert()
        .success()
        .stdout(contains("main"));

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("checkpoints")
        .assert()
        .success()
        .stdout(contains("main-0001"));
}

#[test]
fn checkpoint_listing_ignores_stray_backup_dir_without_manifest() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();

    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    create_checkpoint(&project, "safe").unwrap();
    fs::create_dir_all(dir.path().join(".torpor/timelines/main/backups/main-0002")).unwrap();

    assert_eq!(list_checkpoint_ids(&project).unwrap(), vec!["main-0001"]);
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("checkpoints")
        .assert()
        .success()
        .stdout(contains("main-0001"))
        .stdout(predicates::str::is_match("main-0002").unwrap().not());
}

#[test]
fn checkpoint_listing_rejects_missing_chunk() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    set_storage_format_version(&project, 1);

    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    let created = create_checkpoint(&project, "safe").unwrap();
    let chunk_id = &created.manifest.files[0].chunks[0];
    fs::remove_file(chunk_path(dir.path(), chunk_id)).unwrap();

    assert_torpor_integrity_error(list_checkpoint_ids(&project), "chunk object missing");
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("checkpoints")
        .assert()
        .failure()
        .stderr(contains("chunk object missing"));
}

#[test]
fn checkpoint_listing_rejects_corrupt_priority_pack() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    set_storage_format_version(&project, 1);

    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    let created = create_checkpoint(&project, "safe").unwrap();
    let compressed_hash = &created.manifest.packs[0].compressed_hash;
    fs::write(pack_path(dir.path(), compressed_hash), b"corrupt pack").unwrap();

    assert_torpor_integrity_error(
        list_checkpoint_ids(&project),
        "compressed pack hash mismatch",
    );
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("checkpoints")
        .assert()
        .failure()
        .stderr(contains("compressed pack hash mismatch"));
}

#[test]
fn branch_listing_rejects_tmp_prefixed_timeline_dir() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::create_dir_all(dir.path().join(".torpor/timelines/.tmp-main/backups")).unwrap();

    assert_torpor_integrity_error(list_branch_names(&project), "unsafe timeline branch id");
    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("branches")
        .assert()
        .failure()
        .stderr(contains("unsafe timeline branch id"));
}

#[test]
fn cli_travel_restores_checkpoint_saves_escape_and_reports_new_branch() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();

    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    create_checkpoint(&project, "safe").unwrap();

    fs::write(dir.path().join("story.txt"), "broken").unwrap();
    create_checkpoint(&project, "broken").unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["travel", "--branch", "main", "--checkpoint", "main-0001"])
        .assert()
        .success()
        .stdout(contains("travel complete"))
        .stdout(contains("restored checkpoint: main/main-0001"))
        .stdout(contains("escape checkpoint: main/main-0003"))
        .stdout(contains("new branch: branch-"));

    assert_eq!(
        fs::read_to_string(dir.path().join("story.txt")).unwrap(),
        "safe"
    );

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("status")
        .assert()
        .success()
        .stdout(contains("active branch: branch-"));
    assert_eq!(verify_project(&project).unwrap(), 3);
}

#[test]
fn cli_travel_rejects_missing_target_checkpoint_clearly() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .args(["travel", "--branch", "main", "--checkpoint", "main-9999"])
        .assert()
        .failure()
        .stderr(contains(
            "target checkpoint manifest missing for main/main-9999",
        ));
}

#[test]
fn cli_travel_without_target_requires_interactive_stdin() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("travel")
        .assert()
        .failure()
        .stderr(contains(
            "travel requires --branch and --checkpoint when stdin is not interactive",
        ));
}

#[test]
fn travel_saves_escape_checkpoint_and_creates_new_branch() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();

    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    let safe = create_checkpoint(&project, "safe").unwrap();

    fs::write(dir.path().join("story.txt"), "broken").unwrap();
    create_checkpoint(&project, "broken").unwrap();

    let result = travel_to_checkpoint(&project, BranchId::new("main"), safe.id.clone()).unwrap();

    assert_ne!(result.new_branch.id.as_str(), "main");
    assert_eq!(result.target_branch.as_str(), "main");
    assert_eq!(result.target_checkpoint.as_str(), "main-0001");
    assert_eq!(result.escape_branch.as_str(), "main");
    assert_eq!(result.escape_checkpoint.as_str(), "main-0003");
    assert_eq!(
        fs::read_to_string(dir.path().join("story.txt")).unwrap(),
        "safe"
    );
    assert!(
        project
            .torpor_dir
            .join("timelines/main/backups/main-0003")
            .is_dir()
    );
    assert_eq!(
        result
            .new_branch
            .escaped_from_branch
            .as_ref()
            .unwrap()
            .as_str(),
        "main"
    );
    assert_eq!(
        result
            .new_branch
            .escaped_from_checkpoint
            .as_ref()
            .unwrap()
            .as_str(),
        "main-0003"
    );
    assert_eq!(verify_project(&project).unwrap(), 3);
}

#[test]
fn travel_restores_empty_files_removes_extra_files_and_preserves_metadata_dirs() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();

    fs::create_dir_all(dir.path().join(".git")).unwrap();
    fs::write(dir.path().join(".git/config"), "[core]\n").unwrap();
    fs::write(dir.path().join("story.txt"), "safe").unwrap();
    fs::write(dir.path().join("empty.txt"), "").unwrap();
    let safe = create_checkpoint(&project, "safe").unwrap();

    fs::write(dir.path().join("story.txt"), "broken").unwrap();
    fs::write(dir.path().join("extra.txt"), "remove me").unwrap();
    create_checkpoint(&project, "broken").unwrap();

    travel_to_checkpoint(&project, BranchId::new("main"), safe.id.clone()).unwrap();

    assert_eq!(
        fs::read_to_string(dir.path().join("story.txt")).unwrap(),
        "safe"
    );
    assert_eq!(fs::read(dir.path().join("empty.txt")).unwrap(), b"");
    assert!(!dir.path().join("extra.txt").exists());
    assert!(project.config_path().is_file());
    assert_eq!(
        fs::read_to_string(dir.path().join(".git/config")).unwrap(),
        "[core]\n"
    );
}

#[cfg(unix)]
#[test]
fn travel_replaces_symlinked_parent_before_restoring_nested_file() {
    use std::os::unix::fs::symlink;

    let dir = tempdir().unwrap();
    let outside = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();

    fs::create_dir_all(dir.path().join("dir")).unwrap();
    fs::write(dir.path().join("dir/file.txt"), "safe").unwrap();
    let safe = create_checkpoint(&project, "safe").unwrap();

    fs::remove_dir_all(dir.path().join("dir")).unwrap();
    symlink(outside.path(), dir.path().join("dir")).unwrap();
    create_checkpoint(&project, "broken").unwrap();

    travel_to_checkpoint(&project, BranchId::new("main"), safe.id.clone()).unwrap();

    assert!(!outside.path().join("file.txt").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("dir/file.txt")).unwrap(),
        "safe"
    );
    assert!(
        fs::symlink_metadata(dir.path().join("dir"))
            .unwrap()
            .is_dir()
    );
}

fn assert_torpor_integrity_error<T>(result: torpor::Result<T>, expected: &str) {
    match result {
        Err(TorporError::Integrity(message)) => assert!(
            message.contains(expected),
            "expected integrity error containing {expected:?}, got {message:?}"
        ),
        Err(error) => panic!("expected integrity error, got {error:?}"),
        Ok(_) => panic!("expected integrity error, got ok"),
    }
}

fn chunk_path(root: &std::path::Path, chunk_id: &str) -> std::path::PathBuf {
    root.join(".torpor/objects/chunks")
        .join(&chunk_id[..2])
        .join(chunk_id)
}

fn pack_path(root: &std::path::Path, compressed_hash: &str) -> std::path::PathBuf {
    root.join(".torpor/objects/packs")
        .join(format!("{compressed_hash}.zst"))
}

fn set_storage_format_version(project: &Project, storage_format_version: u32) {
    let mut config = project.read_config().unwrap();
    config.storage_format_version = storage_format_version;
    project.write_config(&config).unwrap();
}
