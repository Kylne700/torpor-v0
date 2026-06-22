use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::Result;
use crate::TorporError;
use crate::archive_store::{
    ArchivedFile, WORKSPACE_ARCHIVE_NAME, WorkspaceArchiveFile, read_verified_workspace_archive,
    write_workspace_archive, write_workspace_archive_from_files,
};
use crate::branches::{
    is_internal_staging_dir_name, storage_safe_active_branch_id, storage_safe_timeline_branch_id,
};
use crate::chunk_store::{Chunk, chunk_bytes};
use crate::fs_scan::scan_workspace;
use crate::graph::Graph;
use crate::manifest::{
    ArchiveRefSummary, CheckpointFile, CheckpointManifest, PackRefSummary, StorageFormat,
};
use crate::object_index::{
    append_chunk_locators, read_verified_chunk_with_locator, rebuild_chunk_locators,
};
use crate::pack_store::{
    PackRef, read_verified_chunk_pack_index, read_verified_pack, write_verified_chunk_pack,
    write_verified_pack,
};
use crate::project::Project;
use crate::types::{BranchId, BranchRecord, CheckpointId, EventKind, Priority};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct CreatedCheckpoint {
    pub id: CheckpointId,
    pub branch_id: BranchId,
    pub manifest: CheckpointManifest,
}

pub fn create_checkpoint(project: &Project, message: &str) -> Result<CreatedCheckpoint> {
    create_checkpoint_with_priority(project, Priority::full(), message)
}

pub fn export_checkpoint_archive(
    project: &Project,
    branch_id: BranchId,
    checkpoint_id: CheckpointId,
    archive_path: &Path,
) -> Result<ArchiveRefSummary> {
    project.ensure_active()?;
    let (backup_dir, manifest) = read_checkpoint_manifest(project, &branch_id, &checkpoint_id)?;
    let files = workspace_archive_files_for_manifest(project, &manifest)?;
    let archive_manifest_path = archive_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(WORKSPACE_ARCHIVE_NAME);
    let archive = write_workspace_archive_from_files(archive_path, archive_manifest_path, &files)?;
    let archived_files = read_verified_workspace_archive(archive_path, &archive)?;
    verify_archive_matches_manifest_files(&archived_files, &manifest.files)?;
    verify_manifest_archives(&backup_dir, &manifest)?;
    crate::intelligence::record_archive_exported(
        project,
        branch_id,
        checkpoint_id,
        archive.path.as_str(),
    )?;
    Ok(archive)
}

pub fn pin_checkpoint_archive(
    project: &Project,
    branch_id: BranchId,
    checkpoint_id: CheckpointId,
) -> Result<ArchiveRefSummary> {
    project.ensure_active()?;
    let (backup_dir, manifest) = read_checkpoint_manifest(project, &branch_id, &checkpoint_id)?;
    let archive_path = backup_dir.join(WORKSPACE_ARCHIVE_NAME);
    if let Some(archive) = manifest
        .archives
        .iter()
        .find(|archive| archive.path == WORKSPACE_ARCHIVE_NAME)
    {
        read_verified_workspace_archive(&archive_path, archive)?;
        let archive = archive.clone();
        crate::intelligence::record_archive_pinned(
            project,
            branch_id,
            checkpoint_id,
            archive.path.as_str(),
        )?;
        return Ok(archive);
    }

    let files = workspace_archive_files_for_manifest(project, &manifest)?;
    let archive =
        write_workspace_archive_from_files(&archive_path, WORKSPACE_ARCHIVE_NAME, &files)?;
    let mut archives = manifest.archives.clone();
    archives.retain(|existing| existing.path != WORKSPACE_ARCHIVE_NAME);
    archives.push(archive.clone());
    let updated_manifest = manifest.with_archives(archives);
    write_manifest_atomically(&backup_dir.join("manifest.json"), &updated_manifest)?;
    let verified_manifest =
        CheckpointManifest::read_verified_manifest(backup_dir.join("manifest.json"))?;
    verify_manifest_archives(&backup_dir, &verified_manifest)?;
    crate::intelligence::record_archive_pinned(
        project,
        branch_id,
        checkpoint_id,
        archive.path.as_str(),
    )?;
    Ok(archive)
}

pub fn create_checkpoint_with_priority(
    project: &Project,
    priority: Priority,
    message: &str,
) -> Result<CreatedCheckpoint> {
    project.ensure_active()?;

    let config = project.read_config()?;
    let branch_id = storage_safe_active_branch_id(&config.active_branch)?;
    let backups_dir = project
        .torpor_dir
        .join("timelines")
        .join(branch_id.as_str())
        .join("backups");
    fs::create_dir_all(&backups_dir)?;

    let checkpoint_id = next_checkpoint_id(&backups_dir, &branch_id)?;
    let backup_dir = backups_dir.join(checkpoint_id.as_str());
    let staging_dir = backups_dir.join(format!(
        ".tmp-{}-{}",
        checkpoint_id.as_str(),
        Uuid::new_v4()
    ));
    fs::create_dir(&staging_dir)?;

    let result =
        write_checkpoint_to_staging(project, &checkpoint_id, &branch_id, priority, &staging_dir);
    let verified_manifest = match result {
        Ok(manifest) => manifest,
        Err(error) => {
            remove_staging_dir(&staging_dir);
            return Err(error);
        }
    };

    if backup_dir.exists() {
        remove_staging_dir(&staging_dir);
        return Err(TorporError::Integrity(format!(
            "checkpoint directory already exists: {}",
            checkpoint_id.as_str()
        )));
    }
    if let Err(error) = fs::rename(&staging_dir, &backup_dir) {
        remove_staging_dir(&staging_dir);
        if backup_dir.exists() {
            return Err(TorporError::Integrity(format!(
                "checkpoint directory already exists: {}",
                checkpoint_id.as_str()
            )));
        }
        return Err(error.into());
    }

    let event = Graph::open(project)?.append_for_branch(
        Some(branch_id.clone()),
        EventKind::CheckpointCreated {
            checkpoint_id: checkpoint_id.clone(),
            priority,
            message: message.to_string(),
        },
    )?;

    let created = CreatedCheckpoint {
        id: checkpoint_id,
        branch_id,
        manifest: verified_manifest,
    };
    crate::intelligence::record_checkpoint(project, &created, message, Some(&event.id))?;

    Ok(created)
}

pub fn list_checkpoint_ids(project: &Project) -> Result<Vec<String>> {
    project.ensure_active()?;

    let timelines_dir = project.torpor_dir.join("timelines");
    if !timelines_dir.exists() {
        return Ok(Vec::new());
    }

    let mut checkpoint_ids = Vec::new();
    for entry in fs::read_dir(timelines_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }

        let branch_name = entry.file_name().into_string().map_err(|_| {
            TorporError::Integrity("unsafe timeline branch id: non-UTF8".to_string())
        })?;

        let branch_id = storage_safe_timeline_branch_id(&branch_name)?;
        checkpoint_ids.extend(list_checkpoint_ids_for_branch(project, &branch_id)?);
    }

    checkpoint_ids.sort();
    Ok(checkpoint_ids)
}

pub fn list_checkpoint_ids_for_branch(
    project: &Project,
    branch_id: &BranchId,
) -> Result<Vec<String>> {
    project.ensure_active()?;
    let branch_id = storage_safe_timeline_branch_id(branch_id.as_str())?;
    let backups_dir = project
        .torpor_dir
        .join("timelines")
        .join(branch_id.as_str())
        .join("backups");
    if !backups_dir.exists() {
        return Ok(Vec::new());
    }

    let mut checkpoint_ids = Vec::new();
    for backup in fs::read_dir(backups_dir)? {
        let backup = backup?;
        if !backup.file_type()?.is_dir() {
            continue;
        }

        let checkpoint_name = backup.file_name().into_string().map_err(|_| {
            TorporError::Integrity(format!(
                "unsafe checkpoint directory id under branch {}: non-UTF8",
                branch_id.as_str()
            ))
        })?;
        if is_internal_staging_dir_name(&checkpoint_name) {
            continue;
        }

        let manifest_path = backup.path().join("manifest.json");
        if !manifest_path.is_file() {
            continue;
        }

        let manifest = CheckpointManifest::read_verified_manifest(&manifest_path)?;
        if manifest.branch_id != branch_id {
            return Err(TorporError::Integrity(format!(
                "manifest branch mismatch for {}/{}",
                branch_id.as_str(),
                checkpoint_name
            )));
        }
        if manifest.checkpoint_id.as_str() != checkpoint_name {
            return Err(TorporError::Integrity(format!(
                "manifest checkpoint mismatch for {}/{}",
                branch_id.as_str(),
                checkpoint_name
            )));
        }

        verify_manifest_objects(project, &backup.path(), &manifest)?;
        checkpoint_ids.push(checkpoint_name);
    }

    checkpoint_ids.sort();
    Ok(checkpoint_ids)
}

pub fn workspace_matches_latest_checkpoint(project: &Project) -> Result<bool> {
    project.ensure_active()?;

    let config = project.read_config()?;
    let branch_id = storage_safe_active_branch_id(&config.active_branch)?;
    let checkpoint_ids = list_checkpoint_ids_for_branch(project, &branch_id)?;
    let Some(checkpoint_id) = latest_checkpoint_id(&branch_id, checkpoint_ids) else {
        return Ok(false);
    };

    let manifest = CheckpointManifest::read_verified_manifest(
        project
            .torpor_dir
            .join("timelines")
            .join(branch_id.as_str())
            .join("backups")
            .join(checkpoint_id.as_str())
            .join("manifest.json"),
    )?;
    let entries = scan_workspace(&project.root)?;
    Ok(entries.len() == manifest.files.len()
        && entries.iter().zip(&manifest.files).all(|(entry, file)| {
            entry.relative_path == file.path
                && entry.len == file.len
                && entry.content_hash == file.hash
        }))
}

pub fn verify_project(project: &Project) -> Result<usize> {
    project.ensure_active()?;
    crate::zero::verify_zero_baseline(project)?;
    let graph_dir = project.torpor_dir.join("graph");
    verify_graph_metadata_file(&graph_dir.join("events.jsonl"))?;
    verify_graph_metadata_file(&graph_dir.join("timelines.jsonl"))?;
    Graph::open(project)?.read_events()?;
    crate::intelligence::verify_intelligence(project)?;

    let timelines_dir = project.torpor_dir.join("timelines");
    if !timelines_dir.exists() {
        return Ok(0);
    }

    let mut verified_count = 0;
    for entry in fs::read_dir(timelines_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }

        let branch_name = entry.file_name().into_string().map_err(|_| {
            TorporError::Integrity("unsafe timeline branch id: non-UTF8".to_string())
        })?;
        let branch_id = storage_safe_timeline_branch_id(&branch_name)?;
        verify_branch_lineage(project, &branch_id, &entry.path())?;
        let backups_dir = entry.path().join("backups");
        if !backups_dir.exists() {
            continue;
        }

        verified_count += verify_backups_dir(project, &branch_id, &backups_dir)?;
    }

    Ok(verified_count)
}

fn latest_checkpoint_id(branch_id: &BranchId, ids: Vec<String>) -> Option<CheckpointId> {
    let prefix = format!("{}-", branch_id.as_str());
    ids.into_iter()
        .filter_map(|id| {
            let sequence = id.strip_prefix(&prefix)?.parse::<u64>().ok()?;
            Some((sequence, id))
        })
        .max_by_key(|(sequence, _)| *sequence)
        .map(|(_, id)| CheckpointId::new(id))
}

fn verify_graph_metadata_file(path: &Path) -> Result<()> {
    let metadata = fs::metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            TorporError::Integrity(format!("missing graph metadata: {}", path.display()))
        } else {
            error.into()
        }
    })?;
    if !metadata.is_file() {
        return Err(TorporError::Integrity(format!(
            "invalid graph metadata: {} is not a regular file",
            path.display()
        )));
    }
    Ok(())
}

fn verify_branch_lineage(project: &Project, branch_id: &BranchId, branch_dir: &Path) -> Result<()> {
    let parent_path = branch_dir.join("parent.json");
    if !parent_path.exists() {
        if branch_id.as_str() == "main" {
            return Ok(());
        }
        return Err(TorporError::Integrity(format!(
            "missing parent metadata for branch {}",
            branch_id.as_str()
        )));
    }
    if !parent_path.is_file() {
        return Err(TorporError::Integrity(format!(
            "invalid parent metadata for branch {}",
            branch_id.as_str()
        )));
    }

    let raw = fs::read_to_string(parent_path)?;
    let record: BranchRecord = serde_json::from_str(&raw).map_err(|error| {
        TorporError::Integrity(format!(
            "corrupt parent metadata for branch {}: {error}",
            branch_id.as_str()
        ))
    })?;
    if record.id != *branch_id {
        return Err(TorporError::Integrity(format!(
            "parent metadata id mismatch for branch {}",
            branch_id.as_str()
        )));
    }

    verify_lineage_reference(
        project,
        branch_id,
        "parent",
        record.parent_branch.as_ref(),
        record.parent_checkpoint.as_ref(),
    )?;
    verify_lineage_reference(
        project,
        branch_id,
        "escaped-from",
        record.escaped_from_branch.as_ref(),
        record.escaped_from_checkpoint.as_ref(),
    )?;

    Ok(())
}

fn verify_lineage_reference(
    project: &Project,
    branch_id: &BranchId,
    label: &str,
    reference_branch: Option<&BranchId>,
    reference_checkpoint: Option<&CheckpointId>,
) -> Result<()> {
    let (Some(reference_branch), Some(reference_checkpoint)) =
        (reference_branch, reference_checkpoint)
    else {
        if reference_branch.is_none() && reference_checkpoint.is_none() {
            return Ok(());
        }
        return Err(TorporError::Integrity(format!(
            "incomplete {label} lineage for branch {}",
            branch_id.as_str()
        )));
    };

    let reference_branch = storage_safe_timeline_branch_id(reference_branch.as_str())?;
    storage_safe_checkpoint_id(label, reference_checkpoint.as_str())?;

    let manifest_path = project
        .torpor_dir
        .join("timelines")
        .join(reference_branch.as_str())
        .join("backups")
        .join(reference_checkpoint.as_str())
        .join("manifest.json");
    if !manifest_path.is_file() {
        return Err(TorporError::Integrity(format!(
            "{label} lineage checkpoint missing for branch {}: {}/{}",
            branch_id.as_str(),
            reference_branch.as_str(),
            reference_checkpoint.as_str()
        )));
    }

    Ok(())
}

fn verify_backups_dir(
    project: &Project,
    branch_id: &BranchId,
    backups_dir: &Path,
) -> Result<usize> {
    let mut verified_count = 0;
    for entry in fs::read_dir(backups_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }

        let checkpoint_name = entry.file_name().into_string().map_err(|_| {
            TorporError::Integrity(format!(
                "unsafe checkpoint directory id under branch {}: non-UTF8",
                branch_id.as_str()
            ))
        })?;
        if is_internal_staging_dir_name(&checkpoint_name) {
            continue;
        }
        storage_safe_checkpoint_id("checkpoint directory", &checkpoint_name)?;

        let manifest_path = entry.path().join("manifest.json");
        if !manifest_path.is_file() {
            return Err(TorporError::Integrity(format!(
                "missing manifest for checkpoint {}/{}",
                branch_id.as_str(),
                checkpoint_name
            )));
        }

        let manifest = CheckpointManifest::read_verified_manifest(&manifest_path)?;
        if manifest.branch_id != *branch_id {
            return Err(TorporError::Integrity(format!(
                "manifest branch mismatch for {}/{}",
                branch_id.as_str(),
                checkpoint_name
            )));
        }
        if manifest.checkpoint_id.as_str() != checkpoint_name {
            return Err(TorporError::Integrity(format!(
                "manifest checkpoint mismatch for {}/{}",
                branch_id.as_str(),
                checkpoint_name
            )));
        }

        verify_manifest_objects(project, &entry.path(), &manifest)?;
        verified_count += 1;
    }

    Ok(verified_count)
}

fn storage_safe_checkpoint_id(label: &str, value: &str) -> Result<()> {
    if value.is_empty()
        || value == "."
        || value == ".."
        || value == ".tmp"
        || is_internal_staging_dir_name(value)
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

fn verify_manifest_objects(
    project: &Project,
    backup_dir: &Path,
    manifest: &CheckpointManifest,
) -> Result<()> {
    validate_manifest_restore_paths(manifest)?;

    for file in &manifest.files {
        match manifest.storage_format() {
            StorageFormat::V1 => verify_manifest_file(project, file)?,
            StorageFormat::V2 => verify_manifest_file_v2(project, file)?,
        }
    }
    for pack in &manifest.packs {
        verify_manifest_pack(project, pack)?;
    }
    verify_manifest_archives(backup_dir, manifest)?;

    Ok(())
}

pub(crate) fn verify_manifest_archives(
    backup_dir: &Path,
    manifest: &CheckpointManifest,
) -> Result<()> {
    let mut seen_paths = HashSet::new();
    for archive in &manifest.archives {
        let relative_path = validate_manifest_archive_path(archive)?;
        let archive_key = manifest_file_path_key(&relative_path)?;
        if !seen_paths.insert(archive_key) {
            return Err(TorporError::Integrity(format!(
                "duplicate workspace archive path {}",
                archive.path
            )));
        }
        let archive_path = backup_dir.join(relative_path);
        if !archive_path.is_file() {
            return Err(TorporError::Integrity(format!(
                "workspace archive missing: {}",
                archive.path
            )));
        }
        let archived_files = read_verified_workspace_archive(&archive_path, archive)?;
        verify_archive_matches_manifest_files(&archived_files, &manifest.files)?;
    }

    Ok(())
}

pub(crate) fn validate_manifest_restore_paths(manifest: &CheckpointManifest) -> Result<()> {
    let mut seen_paths = HashSet::new();
    for file in &manifest.files {
        let relative_path = validate_manifest_file_path(&file.path)?;
        let scan_path = manifest_file_path_key(&relative_path)?;
        if !seen_paths.insert(scan_path) {
            return Err(TorporError::Integrity(format!(
                "duplicate checkpoint file path {}",
                file.path
            )));
        }
    }

    Ok(())
}

pub(crate) fn validate_manifest_file_path(path: &str) -> Result<PathBuf> {
    if path.is_empty() {
        return Err(TorporError::Integrity(
            "checkpoint file path is empty".to_string(),
        ));
    }

    let mut relative = PathBuf::new();
    for component in Path::new(path).components() {
        let Component::Normal(part) = component else {
            return Err(TorporError::Integrity(format!(
                "unsafe checkpoint file path {path:?}"
            )));
        };
        if part == ".torpor" || part == ".git" {
            return Err(TorporError::Integrity(format!(
                "checkpoint file path targets protected directory {path:?}"
            )));
        }
        relative.push(part);
    }

    if relative.as_os_str().is_empty() {
        return Err(TorporError::Integrity(format!(
            "unsafe checkpoint file path {path:?}"
        )));
    }
    Ok(relative)
}

pub(crate) fn manifest_file_path_key(path: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        let Component::Normal(part) = component else {
            return Err(TorporError::Integrity(format!(
                "unsafe checkpoint file path {}",
                path.display()
            )));
        };
        let part = part.to_str().ok_or_else(|| {
            TorporError::Integrity(format!(
                "checkpoint file path is not valid UTF-8: {}",
                path.display()
            ))
        })?;
        parts.push(part);
    }
    Ok(parts.join("/"))
}

fn verify_manifest_file(project: &Project, file: &CheckpointFile) -> Result<()> {
    let reconstructed = reconstruct_file_from_raw_chunks(project, file)?;
    verify_reconstructed_manifest_file(file, &reconstructed)
}

fn reconstruct_file_from_raw_chunks(project: &Project, file: &CheckpointFile) -> Result<Vec<u8>> {
    let mut reconstructed = Vec::new();
    for chunk_id in &file.chunks {
        let prefix = chunk_prefix(chunk_id)?;
        let chunk_path = project
            .torpor_dir
            .join("objects/chunks")
            .join(prefix)
            .join(chunk_id);
        let chunk_bytes = read_verified_chunk_file(&chunk_path, chunk_id)?;
        reconstructed.extend_from_slice(&chunk_bytes);
    }
    Ok(reconstructed)
}

fn verify_manifest_file_v2(project: &Project, file: &CheckpointFile) -> Result<()> {
    let reconstructed = reconstruct_file_from_v2_chunks(project, file)?;
    verify_reconstructed_manifest_file(file, &reconstructed)
}

fn verify_manifest_pack(project: &Project, pack: &PackRefSummary) -> Result<()> {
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
    Ok(())
}

fn validate_manifest_archive_path(archive: &ArchiveRefSummary) -> Result<PathBuf> {
    validate_hash_id(
        "compressed workspace archive hash",
        &archive.compressed_hash,
    )?;
    validate_hash_id("plain workspace archive hash", &archive.plain_hash)?;

    if archive.path.is_empty() {
        return Err(TorporError::Integrity(
            "workspace archive path is empty".to_string(),
        ));
    }

    let mut relative = PathBuf::new();
    for component in Path::new(&archive.path).components() {
        let Component::Normal(part) = component else {
            return Err(TorporError::Integrity(format!(
                "unsafe workspace archive path {:?}",
                archive.path
            )));
        };
        relative.push(part);
    }

    if relative.as_os_str().is_empty() {
        return Err(TorporError::Integrity(format!(
            "unsafe workspace archive path {:?}",
            archive.path
        )));
    }

    Ok(relative)
}

fn verify_archive_matches_manifest_files(
    archived_files: &[ArchivedFile],
    manifest_files: &[CheckpointFile],
) -> Result<()> {
    let mut expected: Vec<_> = manifest_files
        .iter()
        .map(|file| ArchivedFile {
            path: file.path.clone(),
            len: file.len,
            hash: file.hash.clone(),
        })
        .collect();
    expected.sort_by(|a, b| a.path.cmp(&b.path));

    if expected != archived_files {
        return Err(TorporError::Integrity(
            "workspace archive file manifest mismatch".to_string(),
        ));
    }

    Ok(())
}

fn validate_hash_id(label: &str, value: &str) -> Result<()> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(TorporError::Integrity(format!("invalid {label} {value:?}")));
    }
    Ok(())
}

fn write_checkpoint_to_staging(
    project: &Project,
    checkpoint_id: &CheckpointId,
    branch_id: &BranchId,
    priority: Priority,
    staging_dir: &std::path::Path,
) -> Result<CheckpointManifest> {
    if priority.value() == 5 && project.read_config()?.storage_format_version >= 2 {
        return write_v2_checkpoint_to_staging(
            project,
            checkpoint_id,
            branch_id,
            priority,
            staging_dir,
        );
    }

    let entries = scan_workspace(&project.root)?;
    let mut files = Vec::with_capacity(entries.len());
    let mut packs = Vec::new();
    for entry in &entries {
        let bytes = fs::read(&entry.absolute_path)?;
        let chunks = chunk_bytes(&bytes);
        for chunk in &chunks {
            write_chunk(project, &chunk.id, &chunk.bytes)?;
        }

        if priority.value() == 5 {
            let pack = write_verified_pack(&project.torpor_dir.join("objects/packs"), &bytes)?;
            packs.push(PackRefSummary {
                path: entry.relative_path.clone(),
                compressed_hash: pack.compressed_hash,
                plain_hash: pack.plain_hash,
                plain_len: pack.plain_len,
            });
        }

        files.push(CheckpointFile {
            path: entry.relative_path.clone(),
            len: entry.len,
            hash: entry.content_hash.clone(),
            chunks: chunks.into_iter().map(|chunk| chunk.id).collect(),
        });
    }

    let archives = if priority.value() == 5 {
        vec![write_workspace_archive(staging_dir, &entries)?]
    } else {
        Vec::new()
    };

    let manifest = CheckpointManifest::new_with_archives(
        checkpoint_id.clone(),
        branch_id.clone(),
        priority,
        files,
        packs,
        archives,
    );
    let manifest_path = staging_dir.join("manifest.json");
    fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)?;
    CheckpointManifest::read_verified_manifest(&manifest_path)
}

fn write_v2_checkpoint_to_staging(
    project: &Project,
    checkpoint_id: &CheckpointId,
    branch_id: &BranchId,
    priority: Priority,
    staging_dir: &std::path::Path,
) -> Result<CheckpointManifest> {
    let entries = scan_workspace(&project.root)?;
    let packs_dir = v2_packs_dir(project);
    let locator_path = v2_locator_path(project);
    rebuild_chunk_locators(&packs_dir, &locator_path)?;

    let mut files = Vec::with_capacity(entries.len());
    let mut new_chunks = BTreeMap::new();
    for entry in &entries {
        let bytes = fs::read(&entry.absolute_path)?;
        let chunks = chunk_bytes(&bytes);
        for chunk in &chunks {
            if !v2_chunk_exists(project, chunk)? {
                new_chunks
                    .entry(chunk.id.clone())
                    .or_insert_with(|| chunk.clone());
            }
        }

        files.push(CheckpointFile {
            path: entry.relative_path.clone(),
            len: entry.len,
            hash: entry.content_hash.clone(),
            chunks: chunks.into_iter().map(|chunk| chunk.id).collect(),
        });
    }

    if !new_chunks.is_empty() {
        let chunks: Vec<Chunk> = new_chunks.into_values().collect();
        let pack = write_verified_chunk_pack(&packs_dir, &chunks)?;
        let index = read_verified_chunk_pack_index(&pack.index_path)?;
        append_chunk_locators(&locator_path, &index)?;
    }

    verify_v2_manifest_files(project, &files)?;

    let archives = Vec::new();
    let manifest = CheckpointManifest::new_with_archives(
        checkpoint_id.clone(),
        branch_id.clone(),
        priority,
        files,
        Vec::new(),
        archives,
    )
    .with_storage_format(StorageFormat::V2);
    let manifest_path = staging_dir.join("manifest.json");
    fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)?;
    CheckpointManifest::read_verified_manifest(&manifest_path)
}

fn read_checkpoint_manifest(
    project: &Project,
    branch_id: &BranchId,
    checkpoint_id: &CheckpointId,
) -> Result<(PathBuf, CheckpointManifest)> {
    let branch_id = storage_safe_timeline_branch_id(branch_id.as_str())?;
    storage_safe_checkpoint_id("checkpoint", checkpoint_id.as_str())?;
    let backup_dir = project
        .torpor_dir
        .join("timelines")
        .join(branch_id.as_str())
        .join("backups")
        .join(checkpoint_id.as_str());
    let manifest_path = backup_dir.join("manifest.json");
    if !manifest_path.is_file() {
        return Err(TorporError::Integrity(format!(
            "checkpoint manifest missing: {}/{}",
            branch_id.as_str(),
            checkpoint_id.as_str()
        )));
    }
    let manifest = CheckpointManifest::read_verified_manifest(&manifest_path)?;
    if manifest.branch_id != branch_id || manifest.checkpoint_id != *checkpoint_id {
        return Err(TorporError::Integrity(format!(
            "checkpoint manifest identity mismatch: {}/{}",
            branch_id.as_str(),
            checkpoint_id.as_str()
        )));
    }
    Ok((backup_dir, manifest))
}

fn workspace_archive_files_for_manifest(
    project: &Project,
    manifest: &CheckpointManifest,
) -> Result<Vec<WorkspaceArchiveFile>> {
    validate_manifest_restore_paths(manifest)?;
    let mut files = Vec::with_capacity(manifest.files.len());
    for file in &manifest.files {
        let bytes = match manifest.storage_format() {
            StorageFormat::V1 => reconstruct_file_from_raw_chunks(project, file)?,
            StorageFormat::V2 => reconstruct_file_from_v2_chunks(project, file)?,
        };
        verify_reconstructed_manifest_file(file, &bytes)?;
        files.push(WorkspaceArchiveFile {
            path: file.path.clone(),
            bytes,
        });
    }
    Ok(files)
}

fn write_manifest_atomically(path: &Path, manifest: &CheckpointManifest) -> Result<()> {
    let temp_path = path.with_file_name(format!(
        "{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("manifest.json"),
        Uuid::new_v4()
    ));
    fs::write(&temp_path, serde_json::to_string_pretty(manifest)?)?;
    let verified = CheckpointManifest::read_verified_manifest(&temp_path)?;
    if verified != *manifest {
        let _ = fs::remove_file(&temp_path);
        return Err(TorporError::Integrity(
            "manifest write verification mismatch".to_string(),
        ));
    }
    fs::rename(temp_path, path)?;
    Ok(())
}

fn v2_chunk_exists(project: &Project, chunk: &Chunk) -> Result<bool> {
    match read_verified_chunk_with_locator(
        &v2_packs_dir(project),
        &v2_locator_path(project),
        &chunk.id,
    ) {
        Ok(located) => {
            if located.bytes != chunk.bytes {
                return Err(TorporError::Integrity(format!(
                    "located chunk bytes mismatch for {}",
                    chunk.id
                )));
            }
            Ok(true)
        }
        Err(TorporError::Integrity(message))
            if message.contains("verified chunk locator missing chunk") =>
        {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

fn verify_v2_manifest_files(project: &Project, files: &[CheckpointFile]) -> Result<()> {
    for file in files {
        verify_manifest_file_v2(project, file)?;
    }
    Ok(())
}

fn reconstruct_file_from_v2_chunks(project: &Project, file: &CheckpointFile) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for chunk_id in &file.chunks {
        let located = read_verified_chunk_with_locator(
            &v2_packs_dir(project),
            &v2_locator_path(project),
            chunk_id,
        )?;
        bytes.extend_from_slice(&located.bytes);
    }
    Ok(bytes)
}

fn verify_reconstructed_manifest_file(file: &CheckpointFile, reconstructed: &[u8]) -> Result<()> {
    if reconstructed.len() as u64 != file.len {
        return Err(TorporError::Integrity(format!(
            "checkpoint file length mismatch for {}",
            file.path
        )));
    }
    let reconstructed_hash = blake3::hash(reconstructed).to_hex().to_string();
    if reconstructed_hash != file.hash {
        return Err(TorporError::Integrity(format!(
            "checkpoint file hash mismatch for {}",
            file.path
        )));
    }
    Ok(())
}

fn v2_packs_dir(project: &Project) -> std::path::PathBuf {
    project.torpor_dir.join("objects/packs")
}

fn v2_locator_path(project: &Project) -> std::path::PathBuf {
    project
        .torpor_dir
        .join("objects/indexes/chunk-locators.jsonl")
}

fn next_checkpoint_id(backups_dir: &std::path::Path, branch_id: &BranchId) -> Result<CheckpointId> {
    let prefix = format!("{}-", branch_id.as_str());
    let mut max_existing = 0_u64;
    for entry in fs::read_dir(backups_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        if !entry.path().join("manifest.json").is_file() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(number) = name.strip_prefix(&prefix) else {
            continue;
        };
        if let Ok(number) = number.parse::<u64>() {
            max_existing = max_existing.max(number);
        }
    }
    Ok(CheckpointId::new(format!(
        "{}-{next:04}",
        branch_id.as_str(),
        next = max_existing + 1
    )))
}

fn remove_staging_dir(path: &std::path::Path) {
    let _ = fs::remove_dir_all(path);
}

fn write_chunk(project: &Project, chunk_id: &str, bytes: &[u8]) -> Result<()> {
    let prefix = chunk_prefix(chunk_id)?;
    let chunk_dir = project.torpor_dir.join("objects/chunks").join(prefix);
    fs::create_dir_all(&chunk_dir)?;
    let chunk_path = chunk_dir.join(chunk_id);
    if chunk_path.exists() {
        verify_chunk_file(&chunk_path, chunk_id)?;
        return Ok(());
    }

    fs::write(&chunk_path, bytes)?;
    verify_chunk_file(&chunk_path, chunk_id)?;
    Ok(())
}

fn chunk_prefix(chunk_id: &str) -> Result<&str> {
    if chunk_id.len() < 2 || !chunk_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(TorporError::Integrity(format!(
            "invalid chunk id {chunk_id:?}"
        )));
    }

    Ok(&chunk_id[..2])
}

fn verify_chunk_file(path: &std::path::Path, chunk_id: &str) -> Result<()> {
    read_verified_chunk_file(path, chunk_id).map(|_| ())
}

fn read_verified_chunk_file(path: &std::path::Path, chunk_id: &str) -> Result<Vec<u8>> {
    if !path.is_file() {
        return Err(TorporError::Integrity(format!(
            "chunk object missing: {chunk_id}"
        )));
    }

    let existing = fs::read(path)?;
    let existing_hash = blake3::hash(&existing).to_hex().to_string();
    if existing_hash != chunk_id {
        return Err(TorporError::Integrity(format!(
            "chunk hash mismatch for {chunk_id}"
        )));
    }

    Ok(existing)
}
