use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use crate::branches::storage_safe_timeline_branch_id;
use crate::checkpoints::create_checkpoint_with_priority;
use crate::manifest::{CheckpointFile, CheckpointManifest};
use crate::project::Project;
use crate::types::{BranchId, CheckpointId, Priority};
use crate::{Result, TorporError};

const ZERO_ID: &str = "zero-0001";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZeroManifest {
    pub zero_id: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub source_branch: BranchId,
    pub source_checkpoint: CheckpointId,
    pub file_count: usize,
    pub logical_size: u64,
    pub merkle_root: String,
    pub checkpoint_manifest_hash: String,
    pub zero_manifest_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ZeroMerkle {
    zero_id: String,
    merkle_root: String,
    checkpoint_manifest_hash: String,
}

#[derive(Debug, Clone)]
pub struct CreatedZero {
    pub manifest: ZeroManifest,
}

pub fn create_zero_baseline(project: &Project) -> Result<CreatedZero> {
    project.ensure_active()?;
    let zero_dir = zero_dir(project);
    if zero_dir.exists() {
        return Err(TorporError::Integrity(
            "zero baseline already exists".to_string(),
        ));
    }

    let checkpoint = create_checkpoint_with_priority(project, Priority::full(), "zero baseline")?;
    let manifest = ZeroManifest::from_checkpoint(&checkpoint.manifest)?;

    let staging_dir = project
        .torpor_dir
        .join(format!(".tmp-zero-{}", Uuid::new_v4()));
    fs::create_dir(&staging_dir)?;
    let result = write_zero_files(&staging_dir, &manifest);
    if let Err(error) = result {
        remove_dir_best_effort(&staging_dir);
        return Err(error);
    }

    if let Err(error) = fs::rename(&staging_dir, &zero_dir) {
        remove_dir_best_effort(&staging_dir);
        if zero_dir.exists() {
            return Err(TorporError::Integrity(
                "zero baseline already exists".to_string(),
            ));
        }
        return Err(error.into());
    }

    verify_zero_baseline(project)?;
    Ok(CreatedZero { manifest })
}

pub fn zero_status(project: &Project) -> Result<Option<ZeroManifest>> {
    project.ensure_active()?;
    if !zero_manifest_path(project).is_file() {
        return Ok(None);
    }
    verify_zero_baseline(project)?;
    Ok(Some(read_zero_manifest(project)?))
}

pub fn verify_zero_baseline(project: &Project) -> Result<()> {
    let zero_dir = zero_dir(project);
    if !zero_dir.exists() {
        return Ok(());
    }
    if !zero_dir.is_dir() {
        return Err(TorporError::Integrity(
            "zero metadata path is not a directory".to_string(),
        ));
    }

    let zero = read_zero_manifest(project)?;
    let source_branch = storage_safe_timeline_branch_id(zero.source_branch.as_str())?;
    validate_checkpoint_id(zero.source_checkpoint.as_str())?;
    let checkpoint_manifest_path = project
        .torpor_dir
        .join("timelines")
        .join(source_branch.as_str())
        .join("backups")
        .join(zero.source_checkpoint.as_str())
        .join("manifest.json");
    if !checkpoint_manifest_path.is_file() {
        return Err(TorporError::Integrity(format!(
            "zero source checkpoint missing: {}/{}",
            source_branch.as_str(),
            zero.source_checkpoint.as_str()
        )));
    }

    let checkpoint = CheckpointManifest::read_verified_manifest(checkpoint_manifest_path)?;
    if checkpoint.branch_id != source_branch || checkpoint.checkpoint_id != zero.source_checkpoint {
        return Err(TorporError::Integrity(
            "zero source checkpoint identity mismatch".to_string(),
        ));
    }
    let expected = ZeroManifest::from_checkpoint(&checkpoint)?;
    zero.matches_checkpoint(&expected)?;
    verify_zero_merkle(project, &zero)?;

    Ok(())
}

impl ZeroManifest {
    fn from_checkpoint(checkpoint: &CheckpointManifest) -> Result<Self> {
        let logical_size = checkpoint.files.iter().map(|file| file.len).sum();
        let mut manifest = Self {
            zero_id: ZERO_ID.to_string(),
            created_at: checkpoint.created_at,
            source_branch: checkpoint.branch_id.clone(),
            source_checkpoint: checkpoint.checkpoint_id.clone(),
            file_count: checkpoint.files.len(),
            logical_size,
            merkle_root: zero_file_state_root(&checkpoint.files)?,
            checkpoint_manifest_hash: checkpoint.manifest_hash.clone(),
            zero_manifest_hash: String::new(),
        };
        manifest.zero_manifest_hash = manifest.compute_hash()?;
        Ok(manifest)
    }

    fn verify_integrity(&self) -> Result<()> {
        let expected = self.compute_hash()?;
        if self.zero_manifest_hash != expected {
            return Err(TorporError::Integrity(format!(
                "zero manifest hash mismatch: expected {expected}, got {}",
                self.zero_manifest_hash
            )));
        }
        Ok(())
    }

    fn matches_checkpoint(&self, expected: &Self) -> Result<()> {
        if self.zero_id != expected.zero_id
            || self.created_at != expected.created_at
            || self.source_branch != expected.source_branch
            || self.source_checkpoint != expected.source_checkpoint
            || self.file_count != expected.file_count
            || self.logical_size != expected.logical_size
            || self.merkle_root != expected.merkle_root
        {
            return Err(TorporError::Integrity(
                "zero metadata does not match source checkpoint".to_string(),
            ));
        }
        Ok(())
    }

    fn compute_hash(&self) -> Result<String> {
        #[derive(Serialize)]
        struct HashParts<'a> {
            zero_id: &'a str,
            created_at: String,
            source_branch: &'a str,
            source_checkpoint: &'a str,
            file_count: usize,
            logical_size: u64,
            merkle_root: &'a str,
            checkpoint_manifest_hash: &'a str,
        }

        let parts = HashParts {
            zero_id: &self.zero_id,
            created_at: self.created_at.format(&Rfc3339).map_err(|error| {
                TorporError::Integrity(format!("zero timestamp format failed: {error}"))
            })?,
            source_branch: self.source_branch.as_str(),
            source_checkpoint: self.source_checkpoint.as_str(),
            file_count: self.file_count,
            logical_size: self.logical_size,
            merkle_root: &self.merkle_root,
            checkpoint_manifest_hash: &self.checkpoint_manifest_hash,
        };
        Ok(blake3::hash(&serde_json::to_vec(&parts)?)
            .to_hex()
            .to_string())
    }
}

fn zero_file_state_root(files: &[CheckpointFile]) -> Result<String> {
    #[derive(Serialize)]
    struct FileState<'a> {
        path: &'a str,
        len: u64,
        hash: &'a str,
        chunks: &'a [String],
    }

    let mut states: Vec<FileState<'_>> = files
        .iter()
        .map(|file| FileState {
            path: &file.path,
            len: file.len,
            hash: &file.hash,
            chunks: &file.chunks,
        })
        .collect();
    states.sort_by(|a, b| a.path.cmp(b.path));

    Ok(blake3::hash(&serde_json::to_vec(&states)?)
        .to_hex()
        .to_string())
}

fn read_zero_manifest(project: &Project) -> Result<ZeroManifest> {
    let path = zero_manifest_path(project);
    if !path.is_file() {
        return Err(TorporError::Integrity("zero manifest missing".to_string()));
    }
    let manifest: ZeroManifest = serde_json::from_str(&fs::read_to_string(path)?)?;
    manifest.verify_integrity()?;
    Ok(manifest)
}

fn write_zero_files(dir: &Path, manifest: &ZeroManifest) -> Result<()> {
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_string_pretty(manifest)?,
    )?;
    let merkle = ZeroMerkle {
        zero_id: manifest.zero_id.clone(),
        merkle_root: manifest.merkle_root.clone(),
        checkpoint_manifest_hash: manifest.checkpoint_manifest_hash.clone(),
    };
    fs::write(
        dir.join("merkle.json"),
        serde_json::to_string_pretty(&merkle)?,
    )?;
    fs::write(dir.join("summary.md"), zero_summary(manifest))?;
    Ok(())
}

fn verify_zero_merkle(project: &Project, manifest: &ZeroManifest) -> Result<()> {
    let path = zero_merkle_path(project);
    if !path.is_file() {
        return Err(TorporError::Integrity("zero merkle missing".to_string()));
    }
    let merkle: ZeroMerkle = serde_json::from_str(&fs::read_to_string(path)?)?;
    if merkle.zero_id != manifest.zero_id
        || merkle.merkle_root != manifest.merkle_root
        || merkle.checkpoint_manifest_hash != manifest.checkpoint_manifest_hash
    {
        return Err(TorporError::Integrity(
            "zero merkle does not match zero manifest".to_string(),
        ));
    }
    Ok(())
}

fn zero_summary(manifest: &ZeroManifest) -> String {
    format!(
        "# Zero Baseline\n\n- zero id: {}\n- source checkpoint: {}/{}\n- files: {}\n- logical size: {} bytes\n- merkle root: {}\n",
        manifest.zero_id,
        manifest.source_branch.as_str(),
        manifest.source_checkpoint.as_str(),
        manifest.file_count,
        manifest.logical_size,
        manifest.merkle_root
    )
}

fn zero_dir(project: &Project) -> PathBuf {
    project.torpor_dir.join("zero")
}

fn zero_manifest_path(project: &Project) -> PathBuf {
    zero_dir(project).join("manifest.json")
}

fn zero_merkle_path(project: &Project) -> PathBuf {
    zero_dir(project).join("merkle.json")
}

fn validate_checkpoint_id(value: &str) -> Result<()> {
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
            "unsafe zero source checkpoint id {value:?}"
        )));
    }
    Ok(())
}

fn remove_dir_best_effort(path: &Path) {
    let _ = fs::remove_dir_all(path);
}
