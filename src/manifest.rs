use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::types::{BranchId, CheckpointId, Priority};
use crate::{Result, TorporError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointFile {
    pub path: String,
    pub len: u64,
    pub hash: String,
    pub chunks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackRefSummary {
    pub path: String,
    pub compressed_hash: String,
    pub plain_hash: String,
    pub plain_len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveRefSummary {
    pub path: String,
    pub compressed_hash: String,
    pub plain_hash: String,
    pub plain_len: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageFormat {
    #[default]
    V1,
    V2,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointManifest {
    pub checkpoint_id: CheckpointId,
    pub branch_id: BranchId,
    pub priority: Priority,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub files: Vec<CheckpointFile>,
    pub packs: Vec<PackRefSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archives: Vec<ArchiveRefSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    storage_format: Option<StorageFormat>,
    pub manifest_hash: String,
    pub merkle_root: String,
}

impl CheckpointManifest {
    pub fn new(
        checkpoint_id: CheckpointId,
        branch_id: BranchId,
        priority: Priority,
        files: Vec<CheckpointFile>,
        packs: Vec<PackRefSummary>,
    ) -> Self {
        Self::new_with_created_at(
            checkpoint_id,
            branch_id,
            priority,
            OffsetDateTime::now_utc(),
            files,
            packs,
        )
    }

    pub fn try_new(
        checkpoint_id: CheckpointId,
        branch_id: BranchId,
        priority: u8,
        files: Vec<CheckpointFile>,
        packs: Vec<PackRefSummary>,
    ) -> Result<Self> {
        Ok(Self::new(
            checkpoint_id,
            branch_id,
            Priority::new(priority)?,
            files,
            packs,
        ))
    }

    pub fn new_with_created_at(
        checkpoint_id: CheckpointId,
        branch_id: BranchId,
        priority: Priority,
        created_at: OffsetDateTime,
        files: Vec<CheckpointFile>,
        packs: Vec<PackRefSummary>,
    ) -> Self {
        Self::new_with_created_at_and_archives(
            checkpoint_id,
            branch_id,
            priority,
            created_at,
            files,
            packs,
            Vec::new(),
        )
    }

    pub fn new_with_archives(
        checkpoint_id: CheckpointId,
        branch_id: BranchId,
        priority: Priority,
        files: Vec<CheckpointFile>,
        packs: Vec<PackRefSummary>,
        archives: Vec<ArchiveRefSummary>,
    ) -> Self {
        Self::new_with_created_at_and_archives(
            checkpoint_id,
            branch_id,
            priority,
            OffsetDateTime::now_utc(),
            files,
            packs,
            archives,
        )
    }

    pub fn new_with_created_at_and_archives(
        checkpoint_id: CheckpointId,
        branch_id: BranchId,
        priority: Priority,
        created_at: OffsetDateTime,
        mut files: Vec<CheckpointFile>,
        mut packs: Vec<PackRefSummary>,
        mut archives: Vec<ArchiveRefSummary>,
    ) -> Self {
        files.sort_by(|a, b| a.path.cmp(&b.path));
        packs.sort_by(|a, b| a.path.cmp(&b.path));
        archives.sort_by(|a, b| a.path.cmp(&b.path));
        let merkle_root = merkle_root_for_files(&files, &packs, &archives);
        let manifest_hash = manifest_hash_for(ManifestHashParts {
            checkpoint_id: &checkpoint_id,
            branch_id: &branch_id,
            priority,
            created_at,
            files: &files,
            packs: &packs,
            archives: &archives,
            storage_format: None,
            merkle_root: &merkle_root,
        });
        Self {
            checkpoint_id,
            branch_id,
            priority,
            created_at,
            files,
            packs,
            archives,
            storage_format: None,
            manifest_hash,
            merkle_root,
        }
    }

    pub fn storage_format(&self) -> StorageFormat {
        self.storage_format.unwrap_or_default()
    }

    pub fn with_storage_format(mut self, storage_format: StorageFormat) -> Self {
        self.storage_format = Some(storage_format);
        self.recompute_integrity();
        self
    }

    pub fn with_archives(mut self, mut archives: Vec<ArchiveRefSummary>) -> Self {
        archives.sort_by(|a, b| a.path.cmp(&b.path));
        self.archives = archives;
        self.recompute_integrity();
        self
    }

    fn recompute_integrity(&mut self) {
        self.merkle_root = merkle_root_for_files(&self.files, &self.packs, &self.archives);
        self.manifest_hash = manifest_hash_for(ManifestHashParts {
            checkpoint_id: &self.checkpoint_id,
            branch_id: &self.branch_id,
            priority: self.priority,
            created_at: self.created_at,
            files: &self.files,
            packs: &self.packs,
            archives: &self.archives,
            storage_format: self.storage_format,
            merkle_root: &self.merkle_root,
        });
    }

    pub fn from_json_verified(json: &str) -> Result<Self> {
        let manifest: Self = serde_json::from_str(json)?;
        manifest.verify_integrity()?;
        Ok(manifest)
    }

    pub fn read_verified_manifest(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_json_verified(&fs::read_to_string(path)?)
    }

    pub fn verify_integrity(&self) -> Result<()> {
        let expected_merkle_root = merkle_root_for_files(&self.files, &self.packs, &self.archives);
        if self.merkle_root != expected_merkle_root {
            return Err(TorporError::Integrity(format!(
                "manifest merkle root mismatch: expected {expected_merkle_root}, got {}",
                self.merkle_root
            )));
        }

        let expected_manifest_hash = manifest_hash_for(ManifestHashParts {
            checkpoint_id: &self.checkpoint_id,
            branch_id: &self.branch_id,
            priority: self.priority,
            created_at: self.created_at,
            files: &self.files,
            packs: &self.packs,
            archives: &self.archives,
            storage_format: self.storage_format,
            merkle_root: &expected_merkle_root,
        });
        if self.manifest_hash != expected_manifest_hash {
            return Err(TorporError::Integrity(format!(
                "manifest hash mismatch: expected {expected_manifest_hash}, got {}",
                self.manifest_hash
            )));
        }

        Ok(())
    }
}

fn merkle_root_for_files(
    files: &[CheckpointFile],
    packs: &[PackRefSummary],
    archives: &[ArchiveRefSummary],
) -> String {
    let mut leaves: Vec<String> = files
        .iter()
        .map(|file| {
            canonical_hash(&FileLeaf {
                path: &file.path,
                len: file.len,
                hash: &file.hash,
                chunks: &file.chunks,
            })
        })
        .collect();
    leaves.extend(packs.iter().map(|pack| {
        canonical_hash(&PackLeaf {
            path: &pack.path,
            compressed_hash: &pack.compressed_hash,
            plain_hash: &pack.plain_hash,
            plain_len: pack.plain_len,
        })
    }));
    leaves.extend(archives.iter().map(|archive| {
        canonical_hash(&ArchiveLeaf {
            path: &archive.path,
            compressed_hash: &archive.compressed_hash,
            plain_hash: &archive.plain_hash,
            plain_len: archive.plain_len,
        })
    }));
    if leaves.is_empty() {
        return blake3::hash(b"empty").to_hex().to_string();
    }
    while leaves.len() > 1 {
        let mut next = Vec::new();
        for pair in leaves.chunks(2) {
            let right = pair.get(1).unwrap_or(&pair[0]);
            next.push(
                blake3::hash(format!("{}{}", pair[0], right).as_bytes())
                    .to_hex()
                    .to_string(),
            );
        }
        leaves = next;
    }
    leaves.remove(0)
}

fn manifest_hash_for(parts: ManifestHashParts<'_>) -> String {
    if let Some(storage_format) = parts.storage_format {
        return if parts.archives.is_empty() {
            canonical_hash(&ManifestHashPayloadWithStorageFormat {
                checkpoint_id: parts.checkpoint_id,
                branch_id: parts.branch_id,
                priority: parts.priority,
                created_at: parts.created_at,
                files: parts.files,
                packs: parts.packs,
                storage_format,
                merkle_root: parts.merkle_root,
            })
        } else {
            canonical_hash(&ManifestHashPayloadWithArchivesAndStorageFormat {
                checkpoint_id: parts.checkpoint_id,
                branch_id: parts.branch_id,
                priority: parts.priority,
                created_at: parts.created_at,
                files: parts.files,
                packs: parts.packs,
                archives: parts.archives,
                storage_format,
                merkle_root: parts.merkle_root,
            })
        };
    }

    if parts.archives.is_empty() {
        canonical_hash(&ManifestHashPayload {
            checkpoint_id: parts.checkpoint_id,
            branch_id: parts.branch_id,
            priority: parts.priority,
            created_at: parts.created_at,
            files: parts.files,
            packs: parts.packs,
            merkle_root: parts.merkle_root,
        })
    } else {
        canonical_hash(&ManifestHashPayloadWithArchives {
            checkpoint_id: parts.checkpoint_id,
            branch_id: parts.branch_id,
            priority: parts.priority,
            created_at: parts.created_at,
            files: parts.files,
            packs: parts.packs,
            archives: parts.archives,
            merkle_root: parts.merkle_root,
        })
    }
}

fn canonical_hash(value: &impl Serialize) -> String {
    let bytes = serde_json::to_vec(value).expect("manifest integrity payload must serialize");
    blake3::hash(&bytes).to_hex().to_string()
}

#[derive(Serialize)]
struct FileLeaf<'a> {
    path: &'a str,
    len: u64,
    hash: &'a str,
    chunks: &'a [String],
}

#[derive(Serialize)]
struct PackLeaf<'a> {
    path: &'a str,
    compressed_hash: &'a str,
    plain_hash: &'a str,
    plain_len: u64,
}

#[derive(Serialize)]
struct ArchiveLeaf<'a> {
    path: &'a str,
    compressed_hash: &'a str,
    plain_hash: &'a str,
    plain_len: u64,
}

struct ManifestHashParts<'a> {
    checkpoint_id: &'a CheckpointId,
    branch_id: &'a BranchId,
    priority: Priority,
    created_at: OffsetDateTime,
    files: &'a [CheckpointFile],
    packs: &'a [PackRefSummary],
    archives: &'a [ArchiveRefSummary],
    storage_format: Option<StorageFormat>,
    merkle_root: &'a str,
}

#[derive(Serialize)]
struct ManifestHashPayload<'a> {
    checkpoint_id: &'a CheckpointId,
    branch_id: &'a BranchId,
    priority: Priority,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    files: &'a [CheckpointFile],
    packs: &'a [PackRefSummary],
    merkle_root: &'a str,
}

#[derive(Serialize)]
struct ManifestHashPayloadWithArchives<'a> {
    checkpoint_id: &'a CheckpointId,
    branch_id: &'a BranchId,
    priority: Priority,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    files: &'a [CheckpointFile],
    packs: &'a [PackRefSummary],
    archives: &'a [ArchiveRefSummary],
    merkle_root: &'a str,
}

#[derive(Serialize)]
struct ManifestHashPayloadWithStorageFormat<'a> {
    checkpoint_id: &'a CheckpointId,
    branch_id: &'a BranchId,
    priority: Priority,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    files: &'a [CheckpointFile],
    packs: &'a [PackRefSummary],
    storage_format: StorageFormat,
    merkle_root: &'a str,
}

#[derive(Serialize)]
struct ManifestHashPayloadWithArchivesAndStorageFormat<'a> {
    checkpoint_id: &'a CheckpointId,
    branch_id: &'a BranchId,
    priority: Priority,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    files: &'a [CheckpointFile],
    packs: &'a [PackRefSummary],
    archives: &'a [ArchiveRefSummary],
    storage_format: StorageFormat,
    merkle_root: &'a str,
}
