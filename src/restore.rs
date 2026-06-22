use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::branches::BranchStore;
use crate::checkpoints::{
    create_checkpoint_with_priority, manifest_file_path_key, validate_manifest_file_path,
    verify_manifest_archives,
};
use crate::fs_scan::scan_workspace;
use crate::graph::Graph;
use crate::manifest::{CheckpointFile, CheckpointManifest, PackRefSummary, StorageFormat};
use crate::object_index::read_verified_chunk_with_locator;
use crate::pack_store::{PackRef, read_verified_pack};
use crate::project::Project;
use crate::types::{BranchId, BranchRecord, CheckpointId, EventKind, Priority};
use crate::{Result, TorporError};

#[derive(Debug, Clone)]
pub struct TravelResult {
    pub target_branch: BranchId,
    pub target_checkpoint: CheckpointId,
    pub escape_branch: BranchId,
    pub escape_checkpoint: CheckpointId,
    pub new_branch: BranchRecord,
}

pub fn travel_to_checkpoint(
    project: &Project,
    target_branch: BranchId,
    target_checkpoint: CheckpointId,
) -> Result<TravelResult> {
    project.ensure_active()?;
    validate_storage_id("target branch", target_branch.as_str())?;
    validate_storage_id("target checkpoint", target_checkpoint.as_str())?;

    let manifest = read_target_manifest(project, &target_branch, &target_checkpoint)?;
    let staged_files = reconstruct_manifest_files(project, &manifest)?;
    verify_manifest_packs(project, &manifest.packs)?;
    let target_backup_dir = target_backup_dir(project, &target_branch, &target_checkpoint);
    verify_manifest_archives(&target_backup_dir, &manifest)?;

    let priority = Priority::new(project.read_config()?.escape_checkpoint_priority)?;
    let escape_checkpoint = create_checkpoint_with_priority(
        project,
        priority,
        "automatic escape checkpoint before travel",
    )?;
    let escape_branch = escape_checkpoint.branch_id.clone();
    let escape_checkpoint_id = escape_checkpoint.id.clone();

    Graph::open(project)?.append(EventKind::RestoreStarted {
        target_branch: target_branch.clone(),
        target_checkpoint: target_checkpoint.clone(),
    })?;

    restore_workspace(project, &staged_files)?;

    let new_branch = BranchStore::open(project)?.create_continuation_branch(
        target_branch.clone(),
        target_checkpoint.clone(),
        escape_branch.clone(),
        escape_checkpoint_id.clone(),
        None,
    )?;
    let mut config = project.read_config()?;
    config.active_branch = new_branch.id.as_str().to_string();
    project.write_config(&config)?;

    Graph::open(project)?.append(EventKind::RestoreCompleted {
        new_branch: new_branch.id.clone(),
    })?;

    let result = TravelResult {
        target_branch,
        target_checkpoint,
        escape_branch,
        escape_checkpoint: escape_checkpoint_id,
        new_branch,
    };
    crate::intelligence::record_travel(project, &result)?;
    Ok(result)
}

fn read_target_manifest(
    project: &Project,
    target_branch: &BranchId,
    target_checkpoint: &CheckpointId,
) -> Result<CheckpointManifest> {
    let manifest_path =
        target_backup_dir(project, target_branch, target_checkpoint).join("manifest.json");
    if !manifest_path.is_file() {
        return Err(TorporError::Integrity(format!(
            "target checkpoint manifest missing for {}/{}",
            target_branch.as_str(),
            target_checkpoint.as_str()
        )));
    }
    let manifest = CheckpointManifest::read_verified_manifest(manifest_path)?;
    if manifest.branch_id != *target_branch {
        return Err(TorporError::Integrity(format!(
            "manifest branch mismatch for {}/{}",
            target_branch.as_str(),
            target_checkpoint.as_str()
        )));
    }
    if manifest.checkpoint_id != *target_checkpoint {
        return Err(TorporError::Integrity(format!(
            "manifest checkpoint mismatch for {}/{}",
            target_branch.as_str(),
            target_checkpoint.as_str()
        )));
    }
    Ok(manifest)
}

fn target_backup_dir(
    project: &Project,
    target_branch: &BranchId,
    target_checkpoint: &CheckpointId,
) -> PathBuf {
    project
        .torpor_dir
        .join("timelines")
        .join(target_branch.as_str())
        .join("backups")
        .join(target_checkpoint.as_str())
}

fn reconstruct_manifest_files(
    project: &Project,
    manifest: &CheckpointManifest,
) -> Result<Vec<StagedFile>> {
    let mut seen_paths = HashSet::new();
    let mut staged_files = Vec::with_capacity(manifest.files.len());
    for file in &manifest.files {
        let relative_path = validate_manifest_file_path(&file.path)?;
        let scan_path = manifest_file_path_key(&relative_path)?;
        if !seen_paths.insert(scan_path.clone()) {
            return Err(TorporError::Integrity(format!(
                "duplicate checkpoint file path {}",
                file.path
            )));
        }

        let bytes = reconstruct_file(project, manifest, file)?;
        if bytes.len() as u64 != file.len {
            return Err(TorporError::Integrity(format!(
                "checkpoint file length mismatch for {}",
                file.path
            )));
        }
        let hash = blake3::hash(&bytes).to_hex().to_string();
        if hash != file.hash {
            return Err(TorporError::Integrity(format!(
                "checkpoint file hash mismatch for {}",
                file.path
            )));
        }

        staged_files.push(StagedFile {
            relative_path,
            scan_path,
            bytes,
        });
    }
    Ok(staged_files)
}

fn reconstruct_file(
    project: &Project,
    manifest: &CheckpointManifest,
    file: &CheckpointFile,
) -> Result<Vec<u8>> {
    match manifest.storage_format() {
        StorageFormat::V1 => reconstruct_file_from_raw_chunks(project, file),
        StorageFormat::V2 => reconstruct_file_from_v2_chunks(project, file),
    }
}

fn reconstruct_file_from_raw_chunks(project: &Project, file: &CheckpointFile) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for chunk_id in &file.chunks {
        let prefix = chunk_prefix(chunk_id)?;
        let chunk_path = project
            .torpor_dir
            .join("objects/chunks")
            .join(prefix)
            .join(chunk_id);
        let chunk_bytes = read_verified_chunk_file(&chunk_path, chunk_id)?;
        bytes.extend_from_slice(&chunk_bytes);
    }
    Ok(bytes)
}

fn reconstruct_file_from_v2_chunks(project: &Project, file: &CheckpointFile) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for chunk_id in &file.chunks {
        let located = read_verified_chunk_with_locator(
            &project.torpor_dir.join("objects/packs"),
            &project
                .torpor_dir
                .join("objects/indexes/chunk-locators.jsonl"),
            chunk_id,
        )?;
        bytes.extend_from_slice(&located.bytes);
    }
    Ok(bytes)
}

fn verify_manifest_packs(project: &Project, packs: &[PackRefSummary]) -> Result<()> {
    for pack in packs {
        validate_hash_id("compressed pack hash", &pack.compressed_hash)?;
        validate_hash_id("plain pack hash", &pack.plain_hash)?;
        let pack_ref = PackRef {
            path: project
                .torpor_dir
                .join("objects/packs")
                .join(format!("{}.zst", pack.compressed_hash)),
            compressed_hash: pack.compressed_hash.clone(),
            plain_hash: pack.plain_hash.clone(),
            plain_len: pack.plain_len,
        };
        if !pack_ref.path.is_file() {
            return Err(TorporError::Integrity(format!(
                "pack object missing: {}",
                pack.compressed_hash
            )));
        }
        read_verified_pack(&pack_ref)?;
    }
    Ok(())
}

fn restore_workspace(project: &Project, staged_files: &[StagedFile]) -> Result<()> {
    let target_paths: HashSet<String> = staged_files
        .iter()
        .map(|file| file.scan_path.clone())
        .collect();

    for current in scan_workspace(&project.root)? {
        if !target_paths.contains(&current.relative_path) {
            fs::remove_file(current.absolute_path)?;
        }
    }

    for staged in staged_files {
        let target = project.root.join(&staged.relative_path);
        prepare_parent_dirs(&project.root, &staged.relative_path)?;
        remove_non_file_target(&target)?;
        fs::write(target, &staged.bytes)?;
    }

    Ok(())
}

fn prepare_parent_dirs(root: &Path, relative_path: &Path) -> Result<()> {
    let Some(parent) = relative_path.parent() else {
        return Ok(());
    };

    let mut current = root.to_path_buf();
    for component in parent.components() {
        let Component::Normal(part) = component else {
            return Err(TorporError::Integrity(format!(
                "unsafe checkpoint file path {}",
                relative_path.display()
            )));
        };
        current.push(part);
        ensure_real_directory(&current)?;
    }
    Ok(())
}

fn ensure_real_directory(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            let file_type = metadata.file_type();
            if file_type.is_dir() {
                return Ok(());
            }
            if file_type.is_symlink() || file_type.is_file() {
                fs::remove_file(path)?;
                fs::create_dir(path)?;
                return Ok(());
            }
            Err(TorporError::Integrity(format!(
                "cannot replace non-directory restore ancestor {}",
                path.display()
            )))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(path)?;
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

fn remove_non_file_target(target: &Path) -> Result<()> {
    let Ok(metadata) = fs::symlink_metadata(target) else {
        return Ok(());
    };
    let file_type = metadata.file_type();
    if file_type.is_symlink() {
        fs::remove_file(target)?;
    } else if file_type.is_dir() {
        fs::remove_dir_all(target)?;
    }
    Ok(())
}

fn validate_storage_id(label: &str, value: &str) -> Result<()> {
    if value.is_empty()
        || value == "."
        || value == ".."
        || value == ".tmp"
        || value.starts_with(".tmp-")
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    {
        return Err(TorporError::Integrity(format!(
            "unsafe {label} id {value:?}"
        )));
    }
    Ok(())
}

fn chunk_prefix(chunk_id: &str) -> Result<&str> {
    validate_hash_id("chunk id", chunk_id)?;
    Ok(&chunk_id[..2])
}

fn validate_hash_id(label: &str, value: &str) -> Result<()> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(TorporError::Integrity(format!("invalid {label} {value:?}")));
    }
    Ok(())
}

fn read_verified_chunk_file(path: &Path, chunk_id: &str) -> Result<Vec<u8>> {
    if !path.is_file() {
        return Err(TorporError::Integrity(format!(
            "chunk object missing: {chunk_id}"
        )));
    }

    let bytes = fs::read(path)?;
    let hash = blake3::hash(&bytes).to_hex().to_string();
    if hash != chunk_id {
        return Err(TorporError::Integrity(format!(
            "chunk hash mismatch for {chunk_id}"
        )));
    }
    Ok(bytes)
}

struct StagedFile {
    relative_path: PathBuf,
    scan_path: String,
    bytes: Vec<u8>,
}
