use std::fs;
use std::io::Cursor;

use assert_cmd::Command;
use predicates::str::contains;
use tempfile::{Builder, tempdir};
use time::OffsetDateTime;
use torpor::TorporError;
use torpor::archive_store::{
    WORKSPACE_ARCHIVE_COMPRESSION_LEVEL, WORKSPACE_ARCHIVE_NAME, read_verified_workspace_archive,
};
use torpor::branches::BranchStore;
use torpor::checkpoints::{
    create_checkpoint, create_checkpoint_with_priority, export_checkpoint_archive,
    list_checkpoint_ids, pin_checkpoint_archive, verify_project,
};
use torpor::chunk_store::{Chunk, chunk_bytes};
use torpor::fs_scan::scan_workspace;
use torpor::graph::Graph;
use torpor::manifest::{CheckpointFile, CheckpointManifest, PackRefSummary, StorageFormat};
use torpor::object_index::{
    append_chunk_locators, read_verified_chunk_with_locator, rebuild_chunk_locators,
};
use torpor::pack_store::{
    CHUNK_PACK_FORMAT_VERSION, PACK_COMPRESSION_LEVEL, read_verified_chunk_from_pack,
    read_verified_chunk_pack_index, read_verified_pack, verify_chunk_pack,
    write_verified_chunk_pack, write_verified_pack,
};
use torpor::project::Project;
use torpor::types::{BranchId, CheckpointId, EventKind, Priority};

#[test]
fn scan_excludes_torpor_and_is_sorted() {
    fs::create_dir_all("target/checkpoints").unwrap();
    let dir = Builder::new()
        .prefix("scan-workspace-")
        .tempdir_in("target/checkpoints")
        .unwrap();
    let cwd = std::env::current_dir().unwrap();
    let root = dir.path().strip_prefix(&cwd).unwrap_or(dir.path());

    fs::create_dir_all(root.join(".torpor/timelines/main")).unwrap();
    fs::create_dir_all(root.join(".git/objects")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("z.txt"), "z").unwrap();
    fs::write(root.join("src/a.txt"), "a").unwrap();
    fs::write(root.join(".torpor/config.toml"), "active = true").unwrap();
    fs::write(root.join(".git/config"), "[core]\n").unwrap();

    let entries = scan_workspace(root).unwrap();
    let paths: Vec<_> = entries
        .iter()
        .map(|entry| entry.relative_path.as_str())
        .collect();

    assert_eq!(paths, vec!["src/a.txt", "z.txt"]);
    assert!(!paths.iter().any(|path| path.starts_with(".git/")));
    assert!(
        entries
            .iter()
            .all(|entry| entry.absolute_path.is_absolute())
    );

    let src_entry = entries
        .iter()
        .find(|entry| entry.relative_path == "src/a.txt")
        .unwrap();
    assert_eq!(src_entry.len, 1);
    assert_eq!(
        src_entry.content_hash,
        blake3::hash(b"a").to_hex().to_string()
    );

    let z_entry = entries
        .iter()
        .find(|entry| entry.relative_path == "z.txt")
        .unwrap();
    assert_eq!(z_entry.len, 1);
    assert_eq!(
        z_entry.content_hash,
        blake3::hash(b"z").to_hex().to_string()
    );
}

#[cfg(unix)]
#[test]
fn scan_preserves_literal_backslash_filename() {
    fs::create_dir_all("target/checkpoints").unwrap();
    let dir = Builder::new()
        .prefix("scan-workspace-backslash-")
        .tempdir_in("target/checkpoints")
        .unwrap();
    let cwd = std::env::current_dir().unwrap();
    let root = dir.path().strip_prefix(&cwd).unwrap_or(dir.path());

    fs::create_dir_all(root.join("foo")).unwrap();
    fs::write(root.join("foo/bar.txt"), "nested").unwrap();
    fs::write(root.join("foo\\bar.txt"), "flat").unwrap();

    let entries = scan_workspace(root).unwrap();
    let paths: Vec<_> = entries
        .iter()
        .map(|entry| entry.relative_path.as_str())
        .collect();

    assert_eq!(paths, vec!["foo/bar.txt", "foo\\bar.txt"]);
}

#[test]
fn chunking_is_deterministic_and_content_addressed() {
    let data = b"alpha beta gamma alpha beta gamma alpha beta gamma";
    let first = chunk_bytes(data);
    let second = chunk_bytes(data);

    assert_eq!(first, second);
    assert!(first.iter().all(|chunk| chunk.id.len() == 64));
}

#[test]
fn compressed_pack_round_trips_with_hash_verification() {
    let dir = tempdir().unwrap();
    let payload = b"important checkpoint bytes";
    let pack = write_verified_pack(dir.path(), payload).unwrap();
    let restored = read_verified_pack(&pack).unwrap();

    assert_eq!(restored, payload);
}

#[test]
fn chunk_pack_round_trips_unique_chunks_and_deduplicates_repeats() {
    let dir = tempdir().unwrap();
    let first = test_chunk(b"first chunk bytes");
    let second = test_chunk(b"second chunk bytes");

    let pack =
        write_verified_chunk_pack(dir.path(), &[second.clone(), first.clone(), first.clone()])
            .unwrap();
    let index = read_verified_chunk_pack_index(&pack.index_path).unwrap();

    assert_eq!(index.format_version, CHUNK_PACK_FORMAT_VERSION);
    assert_eq!(index.chunks.len(), 2);
    assert!(index.compression.frame_checksum);
    assert_eq!(
        read_verified_chunk_from_pack(&pack, &first.id).unwrap(),
        first.bytes
    );
    assert_eq!(
        read_verified_chunk_from_pack(&pack, &second.id).unwrap(),
        second.bytes
    );
    assert_eq!(verify_chunk_pack(&pack).unwrap(), index);
}

#[test]
fn chunk_pack_read_rejects_corrupt_compressed_payload() {
    let dir = tempdir().unwrap();
    let chunk = test_chunk(b"important chunk bytes");
    let pack = write_verified_chunk_pack(dir.path(), std::slice::from_ref(&chunk)).unwrap();
    fs::write(&pack.payload_path, b"corrupt payload").unwrap();

    assert_integrity_error(
        read_verified_chunk_from_pack(&pack, &chunk.id),
        "compressed chunk pack hash mismatch",
    );
}

#[test]
fn chunk_pack_read_rejects_corrupt_index_offsets_lengths_and_hashes() {
    let dir = tempdir().unwrap();
    let chunk = test_chunk(b"important chunk bytes");
    let pack = write_verified_chunk_pack(dir.path(), std::slice::from_ref(&chunk)).unwrap();

    for field in ["offset", "len", "id"] {
        let mut index_json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&pack.index_path).unwrap()).unwrap();
        index_json["chunks"][0][field] = match field {
            "id" => serde_json::json!("0".repeat(64)),
            _ => serde_json::json!(u64::MAX),
        };
        fs::write(&pack.index_path, index_json.to_string()).unwrap();

        assert_integrity_error(
            read_verified_chunk_from_pack(&pack, &chunk.id),
            "chunk pack index",
        );

        write_verified_chunk_pack(dir.path(), std::slice::from_ref(&chunk)).unwrap();
    }
}

#[test]
fn chunk_pack_write_replaces_existing_corrupt_payload_before_returning() {
    let dir = tempdir().unwrap();
    let chunk = test_chunk(b"important chunk bytes");
    let pack = write_verified_chunk_pack(dir.path(), std::slice::from_ref(&chunk)).unwrap();
    fs::write(&pack.payload_path, b"corrupt payload").unwrap();

    let replaced = write_verified_chunk_pack(dir.path(), std::slice::from_ref(&chunk)).unwrap();

    assert_eq!(replaced.pack_id, pack.pack_id);
    assert_eq!(
        read_verified_chunk_from_pack(&replaced, &chunk.id).unwrap(),
        chunk.bytes
    );
}

#[test]
fn chunk_locator_finds_verified_chunk_from_v2_pack() {
    let dir = tempdir().unwrap();
    let packs_dir = dir.path().join("packs");
    let locator_path = dir.path().join("indexes/chunk-locators.jsonl");
    let first = test_chunk(b"first chunk bytes");
    let second = test_chunk(b"second chunk bytes");
    let pack = write_verified_chunk_pack(&packs_dir, &[first.clone(), second]).unwrap();
    let index = read_verified_chunk_pack_index(&pack.index_path).unwrap();
    append_chunk_locators(&locator_path, &index).unwrap();

    let located = read_verified_chunk_with_locator(&packs_dir, &locator_path, &first.id).unwrap();

    assert_eq!(located.pack_id, pack.pack_id);
    assert_eq!(located.bytes, first.bytes);
}

#[test]
fn chunk_locator_rebuilds_missing_locator_from_pack_indexes() {
    let dir = tempdir().unwrap();
    let packs_dir = dir.path().join("packs");
    let locator_path = dir.path().join("indexes/chunk-locators.jsonl");
    let chunk = test_chunk(b"important chunk bytes");
    write_verified_chunk_pack(&packs_dir, std::slice::from_ref(&chunk)).unwrap();

    let located = read_verified_chunk_with_locator(&packs_dir, &locator_path, &chunk.id).unwrap();

    assert_eq!(located.bytes, chunk.bytes);
    assert!(locator_path.is_file());
}

#[test]
fn corrupt_chunk_locator_record_does_not_bypass_pack_verification() {
    let dir = tempdir().unwrap();
    let packs_dir = dir.path().join("packs");
    let locator_path = dir.path().join("indexes/chunk-locators.jsonl");
    let wanted = test_chunk(b"wanted chunk bytes");
    let wrong = test_chunk(b"wrong chunk bytes");
    let wanted_pack = write_verified_chunk_pack(&packs_dir, std::slice::from_ref(&wanted)).unwrap();
    let wrong_pack = write_verified_chunk_pack(&packs_dir, std::slice::from_ref(&wrong)).unwrap();
    let wrong_index = read_verified_chunk_pack_index(&wrong_pack.index_path).unwrap();
    fs::create_dir_all(locator_path.parent().unwrap()).unwrap();
    fs::write(
        &locator_path,
        format!(
            "{{\"chunk_id\":\"{}\",\"pack_id\":\"{}\",\"index_hash\":\"{}\"}}\n",
            wanted.id, wrong_pack.pack_id, wrong_index.index_hash
        ),
    )
    .unwrap();

    let located = read_verified_chunk_with_locator(&packs_dir, &locator_path, &wanted.id).unwrap();

    assert_eq!(located.pack_id, wanted_pack.pack_id);
    assert_eq!(located.bytes, wanted.bytes);
}

#[test]
fn chunk_locator_conflict_chooses_lowest_verified_pack_id() {
    let dir = tempdir().unwrap();
    let packs_dir = dir.path().join("packs");
    let locator_path = dir.path().join("indexes/chunk-locators.jsonl");
    let shared = test_chunk(b"shared chunk bytes");
    let extra = test_chunk(b"extra chunk bytes");
    let first_pack = write_verified_chunk_pack(&packs_dir, std::slice::from_ref(&shared)).unwrap();
    let second_pack = write_verified_chunk_pack(&packs_dir, &[shared.clone(), extra]).unwrap();
    let first_index = read_verified_chunk_pack_index(&first_pack.index_path).unwrap();
    let second_index = read_verified_chunk_pack_index(&second_pack.index_path).unwrap();
    append_chunk_locators(&locator_path, &second_index).unwrap();
    append_chunk_locators(&locator_path, &first_index).unwrap();
    let expected_pack_id = [first_pack.pack_id.clone(), second_pack.pack_id.clone()]
        .into_iter()
        .min()
        .unwrap();

    let located = read_verified_chunk_with_locator(&packs_dir, &locator_path, &shared.id).unwrap();

    assert_eq!(located.pack_id, expected_pack_id);
    assert_eq!(located.bytes, shared.bytes);
}

#[test]
fn chunk_locator_rebuild_fails_on_corrupt_pack_index() {
    let dir = tempdir().unwrap();
    let packs_dir = dir.path().join("packs");
    let locator_path = dir.path().join("indexes/chunk-locators.jsonl");
    let chunk = test_chunk(b"important chunk bytes");
    let pack = write_verified_chunk_pack(&packs_dir, std::slice::from_ref(&chunk)).unwrap();
    let mut index_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&pack.index_path).unwrap()).unwrap();
    index_json["chunks"][0]["len"] = serde_json::json!(u64::MAX);
    fs::write(&pack.index_path, index_json.to_string()).unwrap();

    assert_torpor_integrity_error(
        rebuild_chunk_locators(&packs_dir, &locator_path),
        "chunk pack index",
    );
}

#[test]
fn pack_read_rejects_wrong_compressed_hash() {
    let dir = tempdir().unwrap();
    let mut pack = write_verified_pack(dir.path(), b"important checkpoint bytes").unwrap();
    pack.compressed_hash = "0".repeat(64);

    assert_integrity_error(read_verified_pack(&pack), "compressed pack hash mismatch");
}

#[test]
fn pack_read_rejects_wrong_plain_hash() {
    let dir = tempdir().unwrap();
    let mut pack = write_verified_pack(dir.path(), b"important checkpoint bytes").unwrap();
    pack.plain_hash = "0".repeat(64);

    assert_integrity_error(read_verified_pack(&pack), "plain pack hash mismatch");
}

#[test]
fn pack_read_rejects_wrong_plain_len() {
    let dir = tempdir().unwrap();
    let mut pack = write_verified_pack(dir.path(), b"important checkpoint bytes").unwrap();
    pack.plain_len += 1;

    assert_integrity_error(read_verified_pack(&pack), "plain pack length mismatch");
}

#[test]
fn write_verified_pack_does_not_use_shared_deterministic_temp_path() {
    let dir = tempdir().unwrap();
    let payload = b"important checkpoint bytes";
    let compressed =
        zstd::stream::encode_all(Cursor::new(payload), PACK_COMPRESSION_LEVEL).unwrap();
    let compressed_hash = blake3::hash(&compressed).to_hex().to_string();
    let deterministic_temp_path = dir.path().join(format!("{compressed_hash}.tmp"));
    fs::write(&deterministic_temp_path, b"sentinel").unwrap();

    let pack = write_verified_pack(dir.path(), payload).unwrap();

    assert_eq!(fs::read(&deterministic_temp_path).unwrap(), b"sentinel");
    assert_eq!(read_verified_pack(&pack).unwrap(), payload);
}

#[test]
fn write_verified_pack_replaces_existing_corrupt_final_pack() {
    let dir = tempdir().unwrap();
    let payload = b"important checkpoint bytes";
    let compressed =
        zstd::stream::encode_all(Cursor::new(payload), PACK_COMPRESSION_LEVEL).unwrap();
    let compressed_hash = blake3::hash(&compressed).to_hex().to_string();
    let final_path = dir.path().join(format!("{compressed_hash}.zst"));
    fs::write(&final_path, b"corrupt").unwrap();

    let pack = write_verified_pack(dir.path(), payload).unwrap();

    assert_eq!(pack.path, final_path);
    assert_eq!(read_verified_pack(&pack).unwrap(), payload);
}

#[test]
fn create_priority_checkpoint_captures_workspace_without_torpor_history() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("app.py"), "print('safe')\n").unwrap();
    fs::write(
        dir.path().join(".torpor/should-not-copy.txt"),
        "internal history",
    )
    .unwrap();

    let created = create_checkpoint(&project, "safe state").unwrap();

    assert_eq!(created.branch_id.as_str(), "main");
    assert_eq!(created.id.as_str(), "main-0001");
    assert_eq!(created.manifest.branch_id.as_str(), "main");
    assert_eq!(created.manifest.checkpoint_id.as_str(), "main-0001");
    assert_eq!(
        created
            .manifest
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        vec!["app.py"]
    );
    assert!(
        created
            .manifest
            .files
            .iter()
            .all(|file| !file.path.starts_with(".torpor/"))
    );
    assert_eq!(
        created
            .manifest
            .packs
            .iter()
            .map(|pack| pack.path.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    assert_eq!(created.manifest.storage_format(), StorageFormat::V2);
    assert!(created.manifest.archives.is_empty());
    assert_eq!(WORKSPACE_ARCHIVE_COMPRESSION_LEVEL, 22);
    assert!(
        dir.path()
            .join(".torpor/timelines/main/backups/main-0001")
            .is_dir()
    );
    let archive_path = dir.path().join(format!(
        ".torpor/timelines/main/backups/main-0001/{WORKSPACE_ARCHIVE_NAME}"
    ));
    assert!(!archive_path.exists());
    let events = Graph::open(&project).unwrap().read_events().unwrap();
    assert!(events.iter().any(|event| {
        event.branch_id.as_ref() == Some(&BranchId::new("main"))
            && matches!(
                &event.kind,
                EventKind::CheckpointCreated { checkpoint_id, priority, message }
                    if checkpoint_id.as_str() == "main-0001"
                        && priority.value() == 5
                        && message == "safe state"
            )
    }));
}

#[test]
fn pin_archive_writes_verified_v2_archive_and_updates_manifest() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    create_checkpoint(&project, "alpha").unwrap();

    let archive = pin_checkpoint_archive(
        &project,
        BranchId::new("main"),
        CheckpointId::new("main-0001"),
    )
    .unwrap();

    assert_eq!(archive.path, WORKSPACE_ARCHIVE_NAME);
    let manifest = CheckpointManifest::read_verified_manifest(
        dir.path()
            .join(".torpor/timelines/main/backups/main-0001/manifest.json"),
    )
    .unwrap();
    assert_eq!(manifest.archives, vec![archive.clone()]);
    let archive_path = dir.path().join(format!(
        ".torpor/timelines/main/backups/main-0001/{WORKSPACE_ARCHIVE_NAME}"
    ));
    let archived = read_verified_workspace_archive(&archive_path, &archive).unwrap();
    assert_eq!(archived[0].path, "a.txt");
    assert_eq!(
        archived[0].hash,
        blake3::hash(b"alpha").to_hex().to_string()
    );
    assert_eq!(verify_project(&project).unwrap(), 1);
}

#[test]
fn export_archive_writes_verified_external_archive_without_pinning_manifest() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    create_checkpoint(&project, "alpha").unwrap();
    let export_path = dir.path().join("exported.tar.zst");

    let archive = export_checkpoint_archive(
        &project,
        BranchId::new("main"),
        CheckpointId::new("main-0001"),
        &export_path,
    )
    .unwrap();

    assert!(export_path.is_file());
    let archived = read_verified_workspace_archive(&export_path, &archive).unwrap();
    assert_eq!(archived[0].path, "a.txt");
    let manifest = CheckpointManifest::read_verified_manifest(
        dir.path()
            .join(".torpor/timelines/main/backups/main-0001/manifest.json"),
    )
    .unwrap();
    assert!(manifest.archives.is_empty());
}

#[test]
fn v2_checkpoint_reuses_existing_chunk_pack_for_renamed_file() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    let content = "alpha beta gamma\n".repeat(1024);
    fs::write(dir.path().join("a.txt"), &content).unwrap();

    let first = create_checkpoint(&project, "alpha").unwrap();
    let first_pack_count = chunk_pack_payload_count(dir.path());
    fs::rename(dir.path().join("a.txt"), dir.path().join("b.txt")).unwrap();
    let second = create_checkpoint(&project, "renamed").unwrap();

    assert_eq!(first.manifest.storage_format(), StorageFormat::V2);
    assert_eq!(second.manifest.storage_format(), StorageFormat::V2);
    assert_eq!(first_pack_count, 1);
    assert_eq!(chunk_pack_payload_count(dir.path()), first_pack_count);
    assert_eq!(
        first.manifest.files[0].chunks,
        second.manifest.files[0].chunks
    );
}

#[test]
fn v2_verify_rejects_corrupt_chunk_pack_payload() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    create_checkpoint(&project, "alpha").unwrap();
    let pack_path = first_chunk_pack_payload_path(dir.path());
    fs::write(pack_path, b"corrupt v2 pack").unwrap();

    assert_torpor_integrity_error(
        verify_project(&project),
        "compressed chunk pack hash mismatch",
    );
}

#[test]
fn v2_travel_restores_from_chunk_pack_without_raw_chunks() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    create_checkpoint(&project, "alpha").unwrap();
    assert!(
        !dir.path()
            .join(format!(
                ".torpor/timelines/main/backups/main-0001/{WORKSPACE_ARCHIVE_NAME}"
            ))
            .exists()
    );
    assert_eq!(verify_project(&project).unwrap(), 1);
    fs::write(dir.path().join("a.txt"), "beta").unwrap();

    torpor::restore::travel_to_checkpoint(
        &project,
        BranchId::new("main"),
        CheckpointId::new("main-0001"),
    )
    .unwrap();

    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "alpha"
    );
    assert_eq!(chunk_object_count(dir.path()), 0);
}

#[test]
fn v1_checkpoint_still_writes_workspace_archive() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    set_storage_format_version(&project, 1);
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();

    let created = create_checkpoint(&project, "alpha").unwrap();

    assert_eq!(
        created
            .manifest
            .archives
            .iter()
            .map(|archive| archive.path.as_str())
            .collect::<Vec<_>>(),
        vec![WORKSPACE_ARCHIVE_NAME]
    );
    assert!(
        dir.path()
            .join(format!(
                ".torpor/timelines/main/backups/main-0001/{WORKSPACE_ARCHIVE_NAME}"
            ))
            .is_file()
    );
}

#[test]
fn lower_priority_checkpoint_skips_workspace_archive_when_explicitly_requested() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();

    let created =
        create_checkpoint_with_priority(&project, Priority::new(3).unwrap(), "alpha").unwrap();

    assert!(created.manifest.archives.is_empty());
    assert!(
        !dir.path()
            .join(format!(
                ".torpor/timelines/main/backups/main-0001/{WORKSPACE_ARCHIVE_NAME}"
            ))
            .exists()
    );
}

#[test]
fn verify_cli_passes_after_checkpoint() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    create_checkpoint(&project, "alpha").unwrap();

    Command::cargo_bin("torpor")
        .unwrap()
        .current_dir(dir.path())
        .arg("verify")
        .assert()
        .success()
        .stdout(contains("verification passed: 1 checkpoint(s)"));
}

#[test]
fn verify_project_rejects_tampered_manifest_hash() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    create_checkpoint(&project, "alpha").unwrap();
    let manifest_path = dir
        .path()
        .join(".torpor/timelines/main/backups/main-0001/manifest.json");
    let mut manifest_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    manifest_json["manifest_hash"] = serde_json::Value::String("0".repeat(64));
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest_json).unwrap(),
    )
    .unwrap();

    assert_torpor_integrity_error(verify_project(&project), "manifest hash mismatch");
}

#[test]
fn verify_project_rejects_missing_checkpoint_chunk() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    set_storage_format_version(&project, 1);
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    let created = create_checkpoint(&project, "alpha").unwrap();
    let chunk_id = &created.manifest.files[0].chunks[0];
    fs::remove_file(chunk_path(dir.path(), chunk_id)).unwrap();

    assert_torpor_integrity_error(verify_project(&project), "chunk object missing");
}

#[test]
fn verify_project_rejects_corrupt_priority_pack() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    set_storage_format_version(&project, 1);
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    let created = create_checkpoint(&project, "alpha").unwrap();
    let compressed_hash = &created.manifest.packs[0].compressed_hash;
    fs::write(pack_path(dir.path(), compressed_hash), b"corrupt pack").unwrap();

    assert_torpor_integrity_error(verify_project(&project), "compressed pack hash mismatch");
}

#[test]
fn verify_project_rejects_corrupt_workspace_archive() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    create_checkpoint(&project, "alpha").unwrap();
    pin_checkpoint_archive(
        &project,
        BranchId::new("main"),
        CheckpointId::new("main-0001"),
    )
    .unwrap();
    fs::write(
        dir.path().join(format!(
            ".torpor/timelines/main/backups/main-0001/{WORKSPACE_ARCHIVE_NAME}"
        )),
        b"corrupt archive",
    )
    .unwrap();

    assert_torpor_integrity_error(
        verify_project(&project),
        "compressed workspace archive hash mismatch",
    );
}

#[test]
fn verify_project_rejects_corrupt_event_graph() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    create_checkpoint(&project, "alpha").unwrap();
    fs::write(
        dir.path().join(".torpor/graph/events.jsonl"),
        "not valid json\n",
    )
    .unwrap();

    assert!(verify_project(&project).is_err());
}

#[test]
fn verify_project_rejects_missing_event_graph_metadata() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::remove_file(dir.path().join(".torpor/graph/events.jsonl")).unwrap();

    assert_torpor_integrity_error(verify_project(&project), "missing graph metadata");
}

#[test]
fn verify_project_rejects_missing_timeline_graph_metadata() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::remove_file(dir.path().join(".torpor/graph/timelines.jsonl")).unwrap();

    assert_torpor_integrity_error(verify_project(&project), "missing graph metadata");
}

#[test]
fn verify_project_rejects_missing_parent_json_for_continuation_branch() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    let parent = create_checkpoint(&project, "alpha").unwrap();
    let branch = BranchStore::open(&project)
        .unwrap()
        .create_continuation_branch(
            parent.branch_id.clone(),
            parent.id.clone(),
            parent.branch_id.clone(),
            parent.id.clone(),
            None,
        )
        .unwrap();
    fs::remove_file(
        dir.path()
            .join(".torpor/timelines")
            .join(branch.id.as_str())
            .join("parent.json"),
    )
    .unwrap();

    assert_torpor_integrity_error(verify_project(&project), "missing parent metadata");
}

#[test]
fn verify_project_rejects_corrupt_parent_json_for_continuation_branch() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    let parent = create_checkpoint(&project, "alpha").unwrap();
    let branch = BranchStore::open(&project)
        .unwrap()
        .create_continuation_branch(
            parent.branch_id.clone(),
            parent.id.clone(),
            parent.branch_id.clone(),
            parent.id.clone(),
            None,
        )
        .unwrap();
    fs::write(
        dir.path()
            .join(".torpor/timelines")
            .join(branch.id.as_str())
            .join("parent.json"),
        "{not valid json",
    )
    .unwrap();

    assert!(verify_project(&project).is_err());
}

#[test]
fn verify_project_rejects_missing_lineage_checkpoint_manifest() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    let parent = create_checkpoint(&project, "alpha").unwrap();
    let branch = BranchStore::open(&project)
        .unwrap()
        .create_continuation_branch(
            parent.branch_id.clone(),
            parent.id.clone(),
            parent.branch_id.clone(),
            parent.id.clone(),
            None,
        )
        .unwrap();
    let parent_path = dir
        .path()
        .join(".torpor/timelines")
        .join(branch.id.as_str())
        .join("parent.json");
    let mut parent_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&parent_path).unwrap()).unwrap();
    parent_json["parent_checkpoint"] = serde_json::Value::String("main-9999".to_string());
    fs::write(
        parent_path,
        serde_json::to_string_pretty(&parent_json).unwrap(),
    )
    .unwrap();

    assert_torpor_integrity_error(verify_project(&project), "lineage checkpoint missing");
}

#[test]
fn checkpoint_listing_rejects_manifest_file_path_targeting_torpor_dir() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    let created = create_checkpoint(&project, "alpha").unwrap();

    let mut files = created.manifest.files.clone();
    files[0].path = ".torpor/evil".to_string();
    write_recomputed_manifest(dir.path(), &created.manifest, files);

    assert_torpor_integrity_error(list_checkpoint_ids(&project), "protected directory");
}

#[test]
fn verify_project_rejects_duplicate_normalized_manifest_file_paths() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::create_dir_all(dir.path().join("dir")).unwrap();
    fs::write(dir.path().join("dir/file.txt"), "alpha").unwrap();
    let created = create_checkpoint(&project, "alpha").unwrap();

    let mut duplicate = created.manifest.files[0].clone();
    duplicate.path = "dir//file.txt".to_string();
    let mut files = created.manifest.files.clone();
    files.push(duplicate);
    write_recomputed_manifest(dir.path(), &created.manifest, files);

    assert_torpor_integrity_error(verify_project(&project), "duplicate checkpoint file path");
}

#[test]
fn verify_project_counts_checkpoints_on_non_active_branches() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    let parent = create_checkpoint(&project, "main").unwrap();
    let branch = BranchStore::open(&project)
        .unwrap()
        .create_continuation_branch(
            parent.branch_id.clone(),
            parent.id.clone(),
            parent.branch_id.clone(),
            parent.id.clone(),
            None,
        )
        .unwrap();
    let mut config = project.read_config().unwrap();
    config.active_branch = branch.id.as_str().to_string();
    project.write_config(&config).unwrap();
    fs::write(dir.path().join("a.txt"), "branch").unwrap();
    create_checkpoint(&project, "branch").unwrap();
    config.active_branch = "main".to_string();
    project.write_config(&config).unwrap();

    assert_eq!(verify_project(&project).unwrap(), 2);
}

#[test]
fn verify_project_rejects_backup_dir_missing_manifest() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    create_checkpoint(&project, "alpha").unwrap();
    fs::create_dir_all(dir.path().join(".torpor/timelines/main/backups/main-0002")).unwrap();

    assert_torpor_integrity_error(verify_project(&project), "missing manifest");
}

#[test]
fn verify_project_ignores_checkpoint_staging_dirs() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    create_checkpoint(&project, "alpha").unwrap();
    fs::create_dir_all(
        dir.path()
            .join(".torpor/timelines/main/backups/.tmp-main-0002-staging"),
    )
    .unwrap();

    assert_eq!(verify_project(&project).unwrap(), 1);
}

#[test]
fn verify_project_rejects_tmp_prefixed_timeline_branch_dir() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::create_dir_all(
        dir.path()
            .join(".torpor/timelines/.tmp-main/backups/.tmp-main-0001"),
    )
    .unwrap();

    assert_torpor_integrity_error(verify_project(&project), "unsafe timeline branch id");
}

#[test]
fn checkpoint_rejects_corrupt_existing_chunk_without_publishing_event() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    set_storage_format_version(&project, 1);
    fs::write(dir.path().join("app.py"), "print('safe')\n").unwrap();
    let first = create_checkpoint(&project, "safe state").unwrap();
    let chunk_id = first.manifest.files[0].chunks[0].clone();
    let chunk_path = dir
        .path()
        .join(".torpor/objects/chunks")
        .join(&chunk_id[..2])
        .join(&chunk_id);
    fs::write(&chunk_path, b"corrupt chunk bytes").unwrap();
    let before_events = checkpoint_created_count(&project);

    assert_torpor_integrity_error(
        create_checkpoint(&project, "same state"),
        "chunk hash mismatch",
    );

    assert_eq!(checkpoint_created_count(&project), before_events);
    assert!(
        !dir.path()
            .join(".torpor/timelines/main/backups/main-0002")
            .exists()
    );
    assert_no_checkpoint_staging_dirs(dir.path());
}

#[test]
fn checkpoint_does_not_skip_ids_for_stray_empty_backup_dir() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    fs::write(dir.path().join("app.py"), "print('safe')\n").unwrap();
    create_checkpoint(&project, "safe state").unwrap();
    fs::create_dir_all(dir.path().join(".torpor/timelines/main/backups/main-0002")).unwrap();
    fs::write(dir.path().join("app.py"), "print('safer')\n").unwrap();
    let before_events = checkpoint_created_count(&project);

    assert_torpor_integrity_error(
        create_checkpoint(&project, "safer state"),
        "checkpoint directory already exists",
    );

    assert_eq!(checkpoint_created_count(&project), before_events);
    assert!(
        !dir.path()
            .join(".torpor/timelines/main/backups/main-0003")
            .exists()
    );
    assert_no_checkpoint_staging_dirs(dir.path());
}

#[test]
fn checkpoint_rejects_unsafe_active_branch_without_creating_branch_dirs() {
    for unsafe_branch in ["../escape", "bad/branch", ".tmp-main", ".tmp"] {
        let dir = tempdir().unwrap();
        let project = Project::at(dir.path());
        project.activate().unwrap();
        fs::write(dir.path().join("app.py"), "print('safe')\n").unwrap();
        let mut config = project.read_config().unwrap();
        config.active_branch = unsafe_branch.to_string();
        project.write_config(&config).unwrap();
        let before_events = checkpoint_created_count(&project);

        assert_torpor_integrity_error(
            create_checkpoint(&project, "unsafe branch"),
            "unsafe active branch id",
        );

        assert_eq!(checkpoint_created_count(&project), before_events);
        assert!(!dir.path().join(".torpor/escape").exists());
        assert!(!dir.path().join(".torpor/timelines/bad").exists());
        assert!(
            !dir.path()
                .join(".torpor/timelines/.tmp-main/backups/.tmp-main-0001")
                .exists()
        );
        assert!(
            !dir.path()
                .join(".torpor/timelines/.tmp/backups/.tmp-0001")
                .exists()
        );
    }
}

#[test]
fn manifest_merkle_root_changes_when_file_hash_changes() {
    let created_at = fixed_manifest_time();
    let manifest_a = CheckpointManifest::new_with_created_at(
        CheckpointId::new("main-0001"),
        BranchId::new("main"),
        Priority::new(5).unwrap(),
        created_at,
        vec![CheckpointFile {
            path: "a.txt".to_string(),
            len: 1,
            hash: "hash-a".to_string(),
            chunks: vec!["chunk-a".to_string()],
        }],
        Vec::new(),
    );
    let manifest_b = CheckpointManifest::new_with_created_at(
        CheckpointId::new("main-0001"),
        BranchId::new("main"),
        Priority::new(5).unwrap(),
        created_at,
        vec![CheckpointFile {
            path: "a.txt".to_string(),
            len: 1,
            hash: "hash-b".to_string(),
            chunks: vec!["chunk-a".to_string()],
        }],
        Vec::new(),
    );

    assert_ne!(manifest_a.merkle_root, manifest_b.merkle_root);
    assert_ne!(manifest_a.manifest_hash, manifest_b.manifest_hash);
}

#[test]
fn manifest_merkle_root_and_hash_change_when_chunks_change() {
    let created_at = fixed_manifest_time();
    let manifest_a = CheckpointManifest::new_with_created_at(
        CheckpointId::new("main-0001"),
        BranchId::new("main"),
        Priority::new(5).unwrap(),
        created_at,
        vec![CheckpointFile {
            path: "a.txt".to_string(),
            len: 1,
            hash: "hash-a".to_string(),
            chunks: vec!["chunk-a".to_string()],
        }],
        Vec::new(),
    );
    let manifest_b = CheckpointManifest::new_with_created_at(
        CheckpointId::new("main-0001"),
        BranchId::new("main"),
        Priority::new(5).unwrap(),
        created_at,
        vec![CheckpointFile {
            path: "a.txt".to_string(),
            len: 1,
            hash: "hash-a".to_string(),
            chunks: vec!["chunk-b".to_string()],
        }],
        Vec::new(),
    );

    assert_ne!(manifest_a.merkle_root, manifest_b.merkle_root);
    assert_ne!(manifest_a.manifest_hash, manifest_b.manifest_hash);
}

#[test]
fn manifest_hashes_are_stable_for_shuffled_inputs() {
    let created_at = fixed_manifest_time();
    let files = vec![
        CheckpointFile {
            path: "b.txt".to_string(),
            len: 2,
            hash: "hash-b".to_string(),
            chunks: vec!["chunk-b".to_string()],
        },
        CheckpointFile {
            path: "a.txt".to_string(),
            len: 1,
            hash: "hash-a".to_string(),
            chunks: vec!["chunk-a".to_string()],
        },
    ];
    let packs = vec![
        PackRefSummary {
            path: "packs/b.zst".to_string(),
            compressed_hash: "compressed-b".to_string(),
            plain_hash: "plain-b".to_string(),
            plain_len: 2,
        },
        PackRefSummary {
            path: "packs/a.zst".to_string(),
            compressed_hash: "compressed-a".to_string(),
            plain_hash: "plain-a".to_string(),
            plain_len: 1,
        },
    ];
    let manifest_a = CheckpointManifest::new_with_created_at(
        CheckpointId::new("main-0001"),
        BranchId::new("main"),
        Priority::new(5).unwrap(),
        created_at,
        files.clone(),
        packs.clone(),
    );
    let manifest_b = CheckpointManifest::new_with_created_at(
        CheckpointId::new("main-0001"),
        BranchId::new("main"),
        Priority::new(5).unwrap(),
        created_at,
        files.into_iter().rev().collect(),
        packs.into_iter().rev().collect(),
    );

    assert_eq!(manifest_a.merkle_root, manifest_b.merkle_root);
    assert_eq!(manifest_a.manifest_hash, manifest_b.manifest_hash);
}

#[test]
fn verified_manifest_parse_accepts_fresh_serialized_manifest() {
    let manifest = sample_manifest();
    let manifest_json = serde_json::to_string(&manifest).unwrap();

    let parsed = CheckpointManifest::from_json_verified(&manifest_json).unwrap();

    assert_eq!(parsed, manifest);
}

#[test]
fn verified_manifest_parse_treats_v1_manifest_without_format_as_legacy_v1() {
    let manifest = sample_manifest();
    let manifest_json = serde_json::to_string(&manifest).unwrap();

    let parsed = CheckpointManifest::from_json_verified(&manifest_json).unwrap();

    assert_eq!(parsed.storage_format(), StorageFormat::V1);
    assert!(!manifest_json.contains("storage_format"));
}

#[test]
fn manifest_with_storage_format_serializes_deterministically() {
    let manifest = sample_manifest().with_storage_format(StorageFormat::V2);
    let first = serde_json::to_string(&manifest).unwrap();
    let second = serde_json::to_string(&manifest).unwrap();

    assert_eq!(first, second);
    assert!(first.contains(r#""storage_format":"v2""#));
}

#[test]
fn verified_manifest_parse_rejects_tampered_storage_format() {
    let manifest = sample_manifest().with_storage_format(StorageFormat::V2);
    let mut manifest_json = serde_json::to_value(manifest).unwrap();
    manifest_json["storage_format"] = serde_json::json!("v1");

    assert_manifest_integrity_error(
        CheckpointManifest::from_json_verified(&manifest_json.to_string()),
        "manifest hash mismatch",
    );
}

#[test]
fn verified_manifest_parse_rejects_tampered_merkle_root() {
    let mut manifest = sample_manifest();
    manifest.merkle_root = "0".repeat(64);
    let manifest_json = serde_json::to_string(&manifest).unwrap();

    assert_manifest_integrity_error(
        CheckpointManifest::from_json_verified(&manifest_json),
        "merkle root mismatch",
    );
}

#[test]
fn verified_manifest_parse_rejects_tampered_manifest_hash() {
    let mut manifest = sample_manifest();
    manifest.manifest_hash = "0".repeat(64);
    let manifest_json = serde_json::to_string(&manifest).unwrap();

    assert_manifest_integrity_error(
        CheckpointManifest::from_json_verified(&manifest_json),
        "manifest hash mismatch",
    );
}

#[test]
fn verified_manifest_parse_rejects_file_chunk_and_pack_mutation_with_stale_hashes() {
    let manifest_json = serde_json::to_value(sample_manifest()).unwrap();
    let cases = [
        (
            "file mutation",
            ["files", "0", "len"].as_slice(),
            serde_json::json!(99),
        ),
        (
            "chunk mutation",
            ["files", "0", "chunks", "0"].as_slice(),
            serde_json::json!("chunk-b"),
        ),
        (
            "pack mutation",
            ["packs", "0", "plain_len"].as_slice(),
            serde_json::json!(99),
        ),
    ];

    for (_name, path, value) in cases {
        let mut tampered = manifest_json.clone();
        replace_json_value(&mut tampered, path, value);
        let tampered_json = serde_json::to_string(&tampered).unwrap();

        assert_manifest_integrity_error(
            CheckpointManifest::from_json_verified(&tampered_json),
            "merkle root mismatch",
        );
    }
}

#[test]
fn manifest_deserialization_rejects_unknown_fields() {
    let manifest_json = r#"{
        "checkpoint_id": "main-0001",
        "branch_id": "main",
        "priority": 5,
        "created_at": "2026-05-13T00:00:00Z",
        "files": [],
        "packs": [],
        "manifest_hash": "hash",
        "merkle_root": "root",
        "extra": true
    }"#;
    let file_json = r#"{
        "path": "a.txt",
        "len": 1,
        "hash": "hash-a",
        "chunks": [],
        "extra": true
    }"#;
    let pack_json = r#"{
        "path": "packs/a.zst",
        "compressed_hash": "compressed-a",
        "plain_hash": "plain-a",
        "plain_len": 1,
        "extra": true
    }"#;

    assert!(serde_json::from_str::<CheckpointManifest>(manifest_json).is_err());
    assert!(CheckpointManifest::from_json_verified(manifest_json).is_err());
    assert!(serde_json::from_str::<CheckpointFile>(file_json).is_err());
    assert!(serde_json::from_str::<PackRefSummary>(pack_json).is_err());
}

#[test]
fn manifest_deserialization_rejects_invalid_priority() {
    let manifest_json = r#"{
        "checkpoint_id": "main-0001",
        "branch_id": "main",
        "priority": 6,
        "created_at": "2026-05-13T00:00:00Z",
        "files": [],
        "packs": [],
        "manifest_hash": "hash",
        "merkle_root": "root"
    }"#;

    assert!(serde_json::from_str::<CheckpointManifest>(manifest_json).is_err());
    assert!(CheckpointManifest::from_json_verified(manifest_json).is_err());
}

#[test]
fn manifest_try_new_rejects_invalid_priority_without_panicking() {
    let result = CheckpointManifest::try_new(
        CheckpointId::new("main-0001"),
        BranchId::new("main"),
        6,
        Vec::new(),
        Vec::new(),
    );

    assert!(matches!(result, Err(TorporError::InvalidPriority(6))));
}

fn assert_integrity_error(result: Result<Vec<u8>, TorporError>, expected: &str) {
    match result {
        Err(TorporError::Integrity(message)) => assert!(
            message.contains(expected),
            "expected integrity error containing {expected:?}, got {message:?}"
        ),
        other => panic!("expected integrity error, got {other:?}"),
    }
}

fn assert_manifest_integrity_error(
    result: Result<CheckpointManifest, TorporError>,
    expected: &str,
) {
    match result {
        Err(TorporError::Integrity(message)) => assert!(
            message.contains(expected),
            "expected integrity error containing {expected:?}, got {message:?}"
        ),
        other => panic!("expected integrity error, got {other:?}"),
    }
}

fn assert_torpor_integrity_error<T: std::fmt::Debug>(
    result: Result<T, TorporError>,
    expected: &str,
) {
    match result {
        Err(TorporError::Integrity(message)) => assert!(
            message.contains(expected),
            "expected integrity error containing {expected:?}, got {message:?}"
        ),
        other => panic!("expected integrity error, got {other:?}"),
    }
}

fn checkpoint_created_count(project: &Project) -> usize {
    Graph::open(project)
        .unwrap()
        .read_events()
        .unwrap()
        .into_iter()
        .filter(|event| matches!(event.kind, EventKind::CheckpointCreated { .. }))
        .count()
}

fn assert_no_checkpoint_staging_dirs(root: &std::path::Path) {
    let backups_dir = root.join(".torpor/timelines/main/backups");
    let names: Vec<_> = fs::read_dir(backups_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();

    assert!(
        names.iter().all(|name| !name.starts_with(".tmp-")),
        "unexpected checkpoint staging directories: {names:?}"
    );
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

fn first_chunk_pack_payload_path(root: &std::path::Path) -> std::path::PathBuf {
    fs::read_dir(root.join(".torpor/objects/packs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().and_then(|extension| extension.to_str()) == Some("zst"))
        .unwrap()
}

fn chunk_pack_payload_count(root: &std::path::Path) -> usize {
    fs::read_dir(root.join(".torpor/objects/packs"))
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .path()
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".pack.zst"))
        })
        .count()
}

fn chunk_object_count(root: &std::path::Path) -> usize {
    let chunks_dir = root.join(".torpor/objects/chunks");
    if !chunks_dir.exists() {
        return 0;
    }
    fs::read_dir(chunks_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .map(|dir| fs::read_dir(dir).unwrap().count())
        .sum()
}

fn set_storage_format_version(project: &Project, storage_format_version: u32) {
    let mut config = project.read_config().unwrap();
    config.storage_format_version = storage_format_version;
    project.write_config(&config).unwrap();
}

fn test_chunk(bytes: &[u8]) -> Chunk {
    Chunk {
        id: blake3::hash(bytes).to_hex().to_string(),
        offset: 0,
        len: bytes.len(),
        bytes: bytes.to_vec(),
    }
}

fn sample_manifest() -> CheckpointManifest {
    CheckpointManifest::new_with_created_at(
        CheckpointId::new("main-0001"),
        BranchId::new("main"),
        Priority::new(5).unwrap(),
        fixed_manifest_time(),
        vec![CheckpointFile {
            path: "a.txt".to_string(),
            len: 1,
            hash: "hash-a".to_string(),
            chunks: vec!["chunk-a".to_string()],
        }],
        vec![PackRefSummary {
            path: "packs/a.zst".to_string(),
            compressed_hash: "compressed-a".to_string(),
            plain_hash: "plain-a".to_string(),
            plain_len: 1,
        }],
    )
}

fn write_recomputed_manifest(
    root: &std::path::Path,
    existing: &CheckpointManifest,
    files: Vec<CheckpointFile>,
) {
    let manifest = CheckpointManifest::new_with_created_at(
        existing.checkpoint_id.clone(),
        existing.branch_id.clone(),
        existing.priority,
        existing.created_at,
        files,
        existing.packs.clone(),
    );
    let manifest_path = root
        .join(".torpor/timelines")
        .join(existing.branch_id.as_str())
        .join("backups")
        .join(existing.checkpoint_id.as_str())
        .join("manifest.json");
    fs::write(
        manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
}

fn replace_json_value(
    value: &mut serde_json::Value,
    path: &[&str],
    replacement: serde_json::Value,
) {
    if path.is_empty() {
        *value = replacement;
        return;
    }

    let next = path[0];
    let child = match value {
        serde_json::Value::Array(items) => &mut items[next.parse::<usize>().unwrap()],
        serde_json::Value::Object(fields) => fields.get_mut(next).unwrap(),
        other => panic!("cannot descend into JSON value {other:?}"),
    };
    replace_json_value(child, &path[1..], replacement);
}

fn fixed_manifest_time() -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap()
}
