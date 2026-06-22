use std::fs;

use time::OffsetDateTime;
use uuid::Uuid;

use crate::graph::Graph;
use crate::project::Project;
use crate::types::{BranchId, BranchRecord, CheckpointId, EventKind};
use crate::{Result, TorporError};

pub struct BranchStore<'a> {
    project: &'a Project,
}

impl<'a> BranchStore<'a> {
    pub fn open(project: &'a Project) -> Result<Self> {
        Ok(Self { project })
    }

    pub fn create_continuation_branch(
        &self,
        parent_branch: BranchId,
        parent_checkpoint: CheckpointId,
        escaped_from_branch: BranchId,
        escaped_from_checkpoint: CheckpointId,
        name: Option<String>,
    ) -> Result<BranchRecord> {
        self.project.ensure_active()?;

        let short = Uuid::new_v4().simple().to_string()[0..8].to_string();
        let branch = BranchRecord {
            id: BranchId::new(format!("branch-{short}")),
            name,
            parent_branch: Some(parent_branch),
            parent_checkpoint: Some(parent_checkpoint),
            escaped_from_branch: Some(escaped_from_branch),
            escaped_from_checkpoint: Some(escaped_from_checkpoint),
            created_at: OffsetDateTime::now_utc(),
        };

        let branch_dir = self
            .project
            .torpor_dir
            .join("timelines")
            .join(branch.id.as_str());
        fs::create_dir_all(branch_dir.join("changes"))?;
        fs::create_dir_all(branch_dir.join("backups"))?;
        fs::create_dir_all(branch_dir.join("sessions"))?;
        fs::create_dir_all(branch_dir.join("summaries"))?;
        fs::write(
            branch_dir.join("parent.json"),
            serde_json::to_string_pretty(&branch)?,
        )?;
        Graph::open(self.project)?.append_for_branch(
            Some(branch.id.clone()),
            EventKind::BranchCreated {
                branch: branch.clone(),
            },
        )?;
        Ok(branch)
    }
}

pub fn list_branch_names(project: &Project) -> Result<Vec<String>> {
    project.ensure_active()?;

    let timelines_dir = project.torpor_dir.join("timelines");
    if !timelines_dir.exists() {
        return Ok(Vec::new());
    }

    let mut branches = Vec::new();
    for entry in fs::read_dir(timelines_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }

        let branch_name = entry.file_name().into_string().map_err(|_| {
            TorporError::Integrity("unsafe timeline branch id: non-UTF8".to_string())
        })?;

        storage_safe_timeline_branch_id(&branch_name)?;
        branches.push(branch_name);
    }

    branches.sort();
    Ok(branches)
}

pub(crate) fn storage_safe_active_branch_id(value: &str) -> Result<BranchId> {
    if !is_storage_safe_branch_id(value) {
        return Err(TorporError::Integrity(format!(
            "unsafe active branch id {value:?}"
        )));
    }

    Ok(BranchId::new(value))
}

pub(crate) fn storage_safe_timeline_branch_id(value: &str) -> Result<BranchId> {
    if !is_storage_safe_branch_id(value) {
        return Err(TorporError::Integrity(format!(
            "unsafe timeline branch id {value:?}"
        )));
    }

    Ok(BranchId::new(value))
}

pub(crate) fn is_internal_staging_dir_name(value: &str) -> bool {
    value.starts_with(".tmp-")
}

fn is_storage_safe_branch_id(value: &str) -> bool {
    !value.is_empty()
        && value != ".tmp"
        && !is_internal_staging_dir_name(value)
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}
