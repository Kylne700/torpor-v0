use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::branches::list_branch_names;
use crate::checkpoints::{
    CreatedCheckpoint, list_checkpoint_ids_for_branch, manifest_file_path_key,
    validate_manifest_file_path,
};
use crate::manifest::{CheckpointFile, CheckpointManifest};
use crate::project::Project;
use crate::restore::TravelResult;
use crate::types::{BranchId, CheckpointId};
use crate::{Result, TorporError};

pub const INTELLIGENCE_VERSION: u8 = 1;
const MAX_COMPACT_ID_LEN: usize = 128;
const MAX_COMPACT_PATH_LEN: usize = 256;
const MAX_COMPACT_TEXT_LEN: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub v: u8,
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
    #[serde(flatten)]
    pub kind: ObservationKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case", deny_unknown_fields)]
pub enum ObservationKind {
    Checkpoint {
        branch: BranchId,
        id: CheckpointId,
        parent: Option<CheckpointId>,
        msg: String,
        event: Option<String>,
    },
    FileCreated {
        path: String,
        at: CheckpointId,
        hash: String,
    },
    FileChanged {
        path: String,
        from: CheckpointId,
        to: CheckpointId,
        old: String,
        new: String,
    },
    FileDeleted {
        path: String,
        at: CheckpointId,
        last_seen: CheckpointId,
    },
    Travel {
        from: String,
        to: String,
        escape: String,
        branch: BranchId,
    },
    Risk {
        path: String,
        why: String,
        score: u8,
        anchor: Option<String>,
    },
    ArchivePinned {
        branch: BranchId,
        checkpoint: CheckpointId,
        archive: String,
    },
    ArchiveExported {
        branch: BranchId,
        checkpoint: CheckpointId,
        archive: String,
    },
    Verify {
        result: String,
        checkpoints: usize,
    },
    Reveal {
        level: u8,
        active_branch: BranchId,
    },
    Transcript {
        branch: BranchId,
        path: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntelligenceIndex {
    pub v: u8,
    pub files: BTreeMap<String, FileIntelligence>,
    pub checkpoints: BTreeMap<String, CheckpointIntelligence>,
    pub branches: BTreeMap<String, BranchIntelligence>,
    pub risks: Vec<RiskIntelligence>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileIntelligence {
    pub checkpoints: Vec<String>,
    pub changes: usize,
    pub risk: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointIntelligence {
    pub changed_paths: Vec<String>,
    pub risk_paths: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BranchIntelligence {
    pub continued_from: Option<String>,
    pub escaped_from: Option<String>,
    pub escape_checkpoint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiskIntelligence {
    pub path: String,
    pub why: String,
    pub score: u8,
    pub anchor: Option<String>,
}

#[derive(Debug, Default)]
struct AnchorState {
    branches: BTreeSet<String>,
    checkpoints: BTreeSet<String>,
    branch_checkpoints: BTreeSet<String>,
    manifests: BTreeMap<String, CheckpointManifest>,
}

pub fn intelligence_dir(project: &Project) -> PathBuf {
    project.torpor_dir.join("intelligence")
}

fn observations_path(project: &Project) -> PathBuf {
    intelligence_dir(project).join("observations.jsonl")
}

fn index_path(project: &Project) -> PathBuf {
    intelligence_dir(project).join("index.json")
}

fn latest_path(project: &Project) -> PathBuf {
    intelligence_dir(project).join("latest.md")
}

fn empty_index() -> IntelligenceIndex {
    IntelligenceIndex {
        v: INTELLIGENCE_VERSION,
        files: BTreeMap::new(),
        checkpoints: BTreeMap::new(),
        branches: BTreeMap::new(),
        risks: Vec::new(),
    }
}

pub fn initialize(project: &Project) -> Result<()> {
    fs::create_dir_all(intelligence_dir(project))?;
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(observations_path(project))?;
    let index = rebuild_index(project)?;
    write_index(project, &index)?;
    write_latest_report(project, &index)?;
    Ok(())
}

pub fn append_observation(project: &Project, kind: ObservationKind) -> Result<Observation> {
    fs::create_dir_all(intelligence_dir(project))?;
    validate_observation_kind(&kind)?;
    let observation = Observation {
        v: INTELLIGENCE_VERSION,
        ts: OffsetDateTime::now_utc(),
        kind,
    };
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(observations_path(project))?;
    writeln!(file, "{}", serde_json::to_string(&observation)?)?;
    Ok(observation)
}

pub fn record_checkpoint(
    project: &Project,
    checkpoint: &CreatedCheckpoint,
    message: &str,
    event_id: Option<&str>,
) -> Result<()> {
    let parent = previous_checkpoint_id(project, &checkpoint.branch_id, &checkpoint.id)?;
    append_observation(
        project,
        ObservationKind::Checkpoint {
            branch: checkpoint.branch_id.clone(),
            id: checkpoint.id.clone(),
            parent: parent.clone(),
            msg: message.to_string(),
            event: event_id.map(str::to_string),
        },
    )?;

    let previous = match &parent {
        Some(parent_id) => Some(read_checkpoint_manifest(
            project,
            &checkpoint.branch_id,
            parent_id,
        )?),
        None => None,
    };
    record_file_differences(project, previous.as_ref(), &checkpoint.manifest)?;
    refresh(project)?;
    Ok(())
}

pub fn record_travel(project: &Project, result: &TravelResult) -> Result<()> {
    let from_checkpoint =
        previous_checkpoint_id(project, &result.escape_branch, &result.escape_checkpoint)?
            .unwrap_or_else(|| result.escape_checkpoint.clone());
    let from = checkpoint_ref(&result.escape_branch, &from_checkpoint);
    let to = checkpoint_ref(&result.target_branch, &result.target_checkpoint);
    let escape = checkpoint_ref(&result.escape_branch, &result.escape_checkpoint);

    append_observation(
        project,
        ObservationKind::Travel {
            from,
            to,
            escape: escape.clone(),
            branch: result.new_branch.id.clone(),
        },
    )?;
    record_changed_before_escape_risks(project, result, escape)?;
    refresh(project)?;
    Ok(())
}

fn record_changed_before_escape_risks(
    project: &Project,
    result: &TravelResult,
    escape_anchor: String,
) -> Result<()> {
    let target_manifest =
        read_checkpoint_manifest(project, &result.target_branch, &result.target_checkpoint)?;
    let escape_manifest =
        read_checkpoint_manifest(project, &result.escape_branch, &result.escape_checkpoint)?;
    let target_files = files_by_path(&target_manifest);
    let escape_files = files_by_path(&escape_manifest);
    let mut changed_paths = BTreeSet::new();

    for (path, escape_file) in &escape_files {
        let differs_from_target = target_files
            .get(path)
            .map(|target_file| target_file.hash != escape_file.hash)
            .unwrap_or(true);
        if differs_from_target {
            changed_paths.insert(path.clone());
        }
    }

    for path in target_files.keys() {
        if !escape_files.contains_key(path) {
            changed_paths.insert(path.clone());
        }
    }

    for path in changed_paths.into_iter().take(20) {
        append_observation(
            project,
            ObservationKind::Risk {
                path,
                why: "changed_before_escape".to_string(),
                score: 2,
                anchor: Some(escape_anchor.clone()),
            },
        )?;
    }

    Ok(())
}

pub fn record_archive_pinned(
    project: &Project,
    branch: BranchId,
    checkpoint: CheckpointId,
    archive: &str,
) -> Result<()> {
    append_observation(
        project,
        ObservationKind::ArchivePinned {
            branch,
            checkpoint,
            archive: archive.to_string(),
        },
    )?;
    refresh(project)?;
    Ok(())
}

pub fn record_archive_exported(
    project: &Project,
    branch: BranchId,
    checkpoint: CheckpointId,
    archive: &str,
) -> Result<()> {
    append_observation(
        project,
        ObservationKind::ArchiveExported {
            branch,
            checkpoint,
            archive: archive.to_string(),
        },
    )?;
    refresh(project)?;
    Ok(())
}

pub fn record_reveal(project: &Project, level: u8) -> Result<()> {
    verify_intelligence(project)?;
    let config = project.read_config()?;
    append_observation(
        project,
        ObservationKind::Reveal {
            level,
            active_branch: BranchId::new(config.active_branch),
        },
    )?;
    refresh(project)?;
    Ok(())
}

pub fn intelligence_summary(project: &Project, level: u8) -> Result<Vec<String>> {
    let index = rebuild_index(project)?;
    let mut lines = Vec::new();
    if level >= 2 {
        lines.push(format!("intelligence files: {}", index.files.len()));
        lines.push(format!("intelligence risks: {}", index.risks.len()));
    }
    if level >= 3 {
        lines.push("risk paths:".to_string());
        for risk in index.risks.iter().take(10) {
            lines.push(format!("- {}: {} ({})", risk.path, risk.why, risk.score));
        }
    }
    if level >= 4 {
        lines.push("connected files:".to_string());
        for (path, file) in index.files.iter().take(10) {
            lines.push(format!("- {}: {} changes", path, file.changes));
        }
    }
    if level >= 5 {
        lines.push("intelligence source: .torpor/intelligence/observations.jsonl".to_string());
    }
    Ok(lines)
}

pub fn analyze(project: &Project) -> Result<String> {
    let index = rebuild_index(project)?;
    let mut lines = vec![
        "Torpor Intelligence Analysis".to_string(),
        format!("Known files: {}", index.files.len()),
        format!("Known checkpoints: {}", index.checkpoints.len()),
        format!("Known branches: {}", index.branches.len()),
        String::new(),
        "Most connected files:".to_string(),
    ];
    for (path, file) in index.files.iter().take(10) {
        lines.push(format!(
            "- {}: {} changes, risk {}",
            path, file.changes, file.risk
        ));
    }
    if !index.risks.is_empty() {
        lines.push(String::new());
        lines.push("Risk signals:".to_string());
        for risk in index.risks.iter().take(10) {
            lines.push(format!("- {}: {} ({})", risk.path, risk.why, risk.score));
        }
    }
    Ok(lines.join("\n"))
}

pub fn file_history(project: &Project, path: &str) -> Result<String> {
    let key = validate_intelligence_path(path)?;
    let index = rebuild_index(project)?;
    let Some(file) = index.files.get(&key) else {
        return Ok(format!(
            "File history: {key}\n(no intelligence observations)"
        ));
    };

    let mut lines = vec![
        format!("File history: {key}"),
        format!("changes: {}", file.changes),
        format!("risk: {}", file.risk),
        "checkpoints:".to_string(),
    ];
    for checkpoint in &file.checkpoints {
        lines.push(format!("- {checkpoint}"));
    }
    Ok(lines.join("\n"))
}

pub fn read_observations(project: &Project) -> Result<Vec<Observation>> {
    let path = observations_path(project);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let file = fs::File::open(path)?;
    let reader = BufReader::new(file);
    let mut observations = Vec::new();
    for (line_number, line) in reader.lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let observation: Observation = serde_json::from_str(&line).map_err(|error| {
            TorporError::Integrity(format!(
                "corrupt intelligence observation at line {}: {error}",
                line_number + 1
            ))
        })?;
        validate_observation(&observation)?;
        observations.push(observation);
    }
    Ok(observations)
}

pub fn rebuild_index(project: &Project) -> Result<IntelligenceIndex> {
    let mut index = empty_index();
    for observation in read_observations(project)? {
        apply_observation(&mut index, &observation)?;
    }
    normalize_index(&mut index);
    Ok(index)
}

pub fn refresh(project: &Project) -> Result<IntelligenceIndex> {
    let index = rebuild_index(project)?;
    write_index(project, &index)?;
    write_latest_report(project, &index)?;
    Ok(index)
}

fn checkpoint_ref(branch: &BranchId, checkpoint: &CheckpointId) -> String {
    format!("{}/{}", branch.as_str(), checkpoint.as_str())
}

fn previous_checkpoint_id(
    project: &Project,
    branch: &BranchId,
    current: &CheckpointId,
) -> Result<Option<CheckpointId>> {
    let ids = list_checkpoint_ids_for_branch(project, branch)?;
    let current_value = checkpoint_sequence(branch, current)?;
    Ok(ids
        .into_iter()
        .filter_map(|id| {
            let checkpoint = CheckpointId::new(id);
            let sequence = checkpoint_sequence(branch, &checkpoint).ok()?;
            (sequence < current_value).then_some((sequence, checkpoint))
        })
        .max_by_key(|(sequence, _)| *sequence)
        .map(|(_, checkpoint)| checkpoint))
}

fn checkpoint_sequence(branch: &BranchId, checkpoint: &CheckpointId) -> Result<u64> {
    let prefix = format!("{}-", branch.as_str());
    checkpoint
        .as_str()
        .strip_prefix(&prefix)
        .ok_or_else(|| {
            TorporError::Integrity(format!(
                "checkpoint {} does not belong to branch {}",
                checkpoint.as_str(),
                branch.as_str()
            ))
        })?
        .parse::<u64>()
        .map_err(|error| {
            TorporError::Integrity(format!(
                "checkpoint {} has invalid sequence: {error}",
                checkpoint.as_str()
            ))
        })
}

fn read_checkpoint_manifest(
    project: &Project,
    branch: &BranchId,
    checkpoint: &CheckpointId,
) -> Result<CheckpointManifest> {
    CheckpointManifest::read_verified_manifest(
        project
            .torpor_dir
            .join("timelines")
            .join(branch.as_str())
            .join("backups")
            .join(checkpoint.as_str())
            .join("manifest.json"),
    )
}

fn record_file_differences(
    project: &Project,
    previous: Option<&CheckpointManifest>,
    current: &CheckpointManifest,
) -> Result<()> {
    let previous_files = previous.map(files_by_path).unwrap_or_default();
    let current_files = files_by_path(current);

    for (path, current_file) in &current_files {
        match previous_files.get(path) {
            None => {
                append_observation(
                    project,
                    ObservationKind::FileCreated {
                        path: path.clone(),
                        at: current.checkpoint_id.clone(),
                        hash: current_file.hash.clone(),
                    },
                )?;
            }
            Some(previous_file) if previous_file.hash != current_file.hash => {
                append_observation(
                    project,
                    ObservationKind::FileChanged {
                        path: path.clone(),
                        from: previous
                            .expect("previous manifest exists when previous file exists")
                            .checkpoint_id
                            .clone(),
                        to: current.checkpoint_id.clone(),
                        old: previous_file.hash.clone(),
                        new: current_file.hash.clone(),
                    },
                )?;
            }
            Some(_) => {}
        }
    }

    if let Some(previous_manifest) = previous {
        for path in previous_files.keys() {
            if !current_files.contains_key(path) {
                append_observation(
                    project,
                    ObservationKind::FileDeleted {
                        path: path.clone(),
                        at: current.checkpoint_id.clone(),
                        last_seen: previous_manifest.checkpoint_id.clone(),
                    },
                )?;
                append_observation(
                    project,
                    ObservationKind::Risk {
                        path: path.clone(),
                        why: "deleted_file".to_string(),
                        score: 1,
                        anchor: Some(current.checkpoint_id.as_str().to_string()),
                    },
                )?;
            }
        }
    }

    Ok(())
}

fn files_by_path(manifest: &CheckpointManifest) -> BTreeMap<String, CheckpointFile> {
    manifest
        .files
        .iter()
        .map(|file| (file.path.clone(), file.clone()))
        .collect()
}

fn write_index(project: &Project, index: &IntelligenceIndex) -> Result<()> {
    fs::create_dir_all(intelligence_dir(project))?;
    fs::write(index_path(project), serde_json::to_string_pretty(index)?)?;
    Ok(())
}

pub fn write_latest_report(project: &Project, index: &IntelligenceIndex) -> Result<()> {
    fs::create_dir_all(intelligence_dir(project))?;
    fs::write(latest_path(project), render_latest_report(index))?;
    Ok(())
}

fn render_latest_report(index: &IntelligenceIndex) -> String {
    let mut lines = vec!["# Torpor Intelligence Report".to_string(), String::new()];
    lines.push(format!("Known files: {}", index.files.len()));
    lines.push(format!("Known checkpoints: {}", index.checkpoints.len()));
    lines.push(format!("Known branches: {}", index.branches.len()));
    lines.push(String::new());
    lines.push("Most connected files:".to_string());
    for (path, file) in index.files.iter().take(10) {
        lines.push(format!(
            "- {} (changes: {}, risk: {})",
            path, file.changes, file.risk
        ));
    }
    if !index.risks.is_empty() {
        lines.push(String::new());
        lines.push("Risk signals:".to_string());
        for risk in index.risks.iter().take(10) {
            lines.push(format!("- {}: {} ({})", risk.path, risk.why, risk.score));
        }
    }
    lines.join("\n")
}

fn validate_observation(observation: &Observation) -> Result<()> {
    if observation.v != INTELLIGENCE_VERSION {
        return Err(TorporError::Integrity(format!(
            "unsupported intelligence observation version {}",
            observation.v
        )));
    }
    validate_observation_kind(&observation.kind)
}

fn validate_observation_kind(kind: &ObservationKind) -> Result<()> {
    match kind {
        ObservationKind::Checkpoint { msg, event, .. } => {
            validate_compact_text(msg, "checkpoint message", MAX_COMPACT_TEXT_LEN)?;
            if let Some(event) = event {
                validate_compact_text(event, "checkpoint event", MAX_COMPACT_ID_LEN)?;
            }
        }
        ObservationKind::FileCreated { path, hash, .. } => {
            validate_intelligence_path(path)?;
            validate_required_compact(hash, "file hash", MAX_COMPACT_ID_LEN)?;
        }
        ObservationKind::FileChanged { path, old, new, .. } => {
            validate_intelligence_path(path)?;
            validate_required_compact(old, "file hash", MAX_COMPACT_ID_LEN)?;
            validate_required_compact(new, "file hash", MAX_COMPACT_ID_LEN)?;
        }
        ObservationKind::FileDeleted { path, .. } => {
            validate_intelligence_path(path)?;
        }
        ObservationKind::Travel {
            from, to, escape, ..
        } => {
            validate_required_compact(from, "travel source", MAX_COMPACT_ID_LEN)?;
            validate_required_compact(to, "travel destination", MAX_COMPACT_ID_LEN)?;
            validate_required_compact(escape, "travel checkpoint", MAX_COMPACT_ID_LEN)?;
        }
        ObservationKind::Risk {
            path, why, anchor, ..
        } => {
            validate_intelligence_path(path)?;
            validate_compact_text(why, "risk reason", MAX_COMPACT_TEXT_LEN)?;
            validate_risk_anchor(anchor)?;
        }
        ObservationKind::ArchivePinned { archive, .. }
        | ObservationKind::ArchiveExported { archive, .. }
        | ObservationKind::Transcript { path: archive, .. } => {
            validate_safe_relative_path(archive)?;
        }
        ObservationKind::Verify { result, .. } => {
            if result != "passed" && result != "failed" {
                return Err(TorporError::Integrity(format!(
                    "invalid intelligence verify result {result:?}"
                )));
            }
        }
        ObservationKind::Reveal { level, .. } => {
            if !(1..=5).contains(level) {
                return Err(TorporError::Integrity(format!(
                    "invalid intelligence reveal level {level}"
                )));
            }
        }
    }
    Ok(())
}

fn validate_intelligence_path(path: &str) -> Result<String> {
    validate_required_compact(path, "file path", MAX_COMPACT_PATH_LEN)?;
    validate_normal_relative_components(path, "unsafe intelligence file path")?;
    let relative = validate_manifest_file_path(path)
        .map_err(|_| TorporError::Integrity(format!("unsafe intelligence file path {path:?}")))?;
    manifest_file_path_key(&relative)
}

fn validate_safe_relative_path(path: &str) -> Result<()> {
    validate_required_compact(path, "path", MAX_COMPACT_PATH_LEN)?;
    validate_normal_relative_components(path, "unsafe intelligence path")
}

fn validate_risk_anchor(anchor: &Option<String>) -> Result<()> {
    let Some(anchor) = anchor else {
        return Ok(());
    };
    validate_required_compact(anchor, "risk anchor", MAX_COMPACT_ID_LEN)?;
    validate_normal_relative_components(anchor, "invalid intelligence risk anchor")
}

fn validate_normal_relative_components(value: &str, message: &str) -> Result<()> {
    if value.contains('\\') || value.starts_with('/') || is_windows_absolute(value) {
        return Err(TorporError::Integrity(format!("{message} {value:?}")));
    }
    for part in value.split('/') {
        if part.is_empty() || part == "." || part == ".." || part == ".torpor" || part == ".git" {
            return Err(TorporError::Integrity(format!("{message} {value:?}")));
        }
    }
    Ok(())
}

fn validate_required_compact(value: &str, label: &str, max_len: usize) -> Result<()> {
    if value.is_empty() {
        return Err(TorporError::Integrity(format!(
            "invalid intelligence {label}: empty"
        )));
    }
    validate_compact_text(value, label, max_len)
}

fn validate_compact_text(value: &str, label: &str, max_len: usize) -> Result<()> {
    if value.len() > max_len {
        return Err(TorporError::Integrity(format!(
            "invalid intelligence {label}: too long"
        )));
    }
    if value.chars().any(char::is_control) {
        return Err(TorporError::Integrity(format!(
            "invalid intelligence {label}: contains control characters"
        )));
    }
    Ok(())
}

fn is_windows_absolute(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/'
}

fn apply_observation(index: &mut IntelligenceIndex, observation: &Observation) -> Result<()> {
    match &observation.kind {
        ObservationKind::Checkpoint {
            branch,
            id,
            parent: _,
            msg: _,
            event: _,
        } => {
            index
                .branches
                .entry(branch.as_str().to_string())
                .or_default();
            index
                .checkpoints
                .entry(id.as_str().to_string())
                .or_default();
        }
        ObservationKind::FileCreated { path, at, hash: _ } => {
            add_file_change(index, path, at.as_str(), None)?;
        }
        ObservationKind::FileChanged {
            path,
            from: _,
            to,
            old: _,
            new: _,
        } => {
            add_file_change(index, path, to.as_str(), None)?;
        }
        ObservationKind::FileDeleted {
            path,
            at,
            last_seen: _,
        } => {
            add_file_change(index, path, at.as_str(), Some("deleted"))?;
        }
        ObservationKind::Travel {
            from,
            to,
            escape,
            branch,
        } => {
            index.branches.insert(
                branch.as_str().to_string(),
                BranchIntelligence {
                    continued_from: Some(to.clone()),
                    escaped_from: Some(from.clone()),
                    escape_checkpoint: Some(escape.clone()),
                },
            );
        }
        ObservationKind::Risk {
            path,
            why,
            score,
            anchor,
        } => {
            let key = validate_intelligence_path(path)?;
            let file = index.files.entry(key.clone()).or_default();
            file.risk = file.risk.saturating_add(*score);
            index.risks.push(RiskIntelligence {
                path: key,
                why: why.clone(),
                score: *score,
                anchor: anchor.clone(),
            });
        }
        ObservationKind::ArchivePinned { .. }
        | ObservationKind::ArchiveExported { .. }
        | ObservationKind::Verify { .. }
        | ObservationKind::Reveal { .. }
        | ObservationKind::Transcript { .. } => {}
    }
    Ok(())
}

fn add_file_change(
    index: &mut IntelligenceIndex,
    path: &str,
    checkpoint: &str,
    marker: Option<&str>,
) -> Result<()> {
    let key = validate_intelligence_path(path)?;
    let file = index.files.entry(key.clone()).or_default();
    file.changes += 1;
    file.checkpoints.push(checkpoint.to_string());
    let checkpoint_entry = index.checkpoints.entry(checkpoint.to_string()).or_default();
    checkpoint_entry.changed_paths.push(key.clone());
    if marker == Some("deleted") {
        checkpoint_entry.risk_paths.push(key);
    }
    Ok(())
}

fn normalize_index(index: &mut IntelligenceIndex) {
    for file in index.files.values_mut() {
        let mut checkpoints: BTreeSet<String> = file.checkpoints.iter().cloned().collect();
        file.checkpoints = checkpoints.iter().cloned().collect();
        checkpoints.clear();
    }
    for checkpoint in index.checkpoints.values_mut() {
        checkpoint.changed_paths.sort();
        checkpoint.changed_paths.dedup();
        checkpoint.risk_paths.sort();
        checkpoint.risk_paths.dedup();
    }
    index.risks.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.why.cmp(&right.why))
    });
}

pub fn verify_intelligence(project: &Project) -> Result<()> {
    require_active_intelligence_store(project)?;
    let observations = read_observations(project)?;
    for observation in &observations {
        validate_observation(observation)?;
    }
    validate_observation_anchors(project, &observations)?;

    let rebuilt = rebuild_index(project)?;
    if index_path(project).is_file() {
        let existing: IntelligenceIndex =
            serde_json::from_str(&fs::read_to_string(index_path(project))?)?;
        if existing != rebuilt {
            return Err(TorporError::Integrity(
                "intelligence index does not match rebuilt observations".to_string(),
            ));
        }
    }

    if latest_path(project).is_file() {
        let latest = fs::read_to_string(latest_path(project))?;
        if latest != render_latest_report(&rebuilt) {
            return Err(TorporError::Integrity(
                "intelligence latest report does not match rebuilt observations".to_string(),
            ));
        }
    }

    Ok(())
}

fn validate_observation_anchors(project: &Project, observations: &[Observation]) -> Result<()> {
    let anchors = read_anchor_state(project)?;
    for observation in observations {
        match &observation.kind {
            ObservationKind::Checkpoint {
                branch, id, parent, ..
            } => {
                require_branch(&anchors, branch, "checkpoint branch")?;
                require_branch_checkpoint(&anchors, branch, id, "checkpoint")?;
                if let Some(parent) = parent {
                    require_branch_checkpoint(&anchors, branch, parent, "checkpoint parent")?;
                }
            }
            ObservationKind::FileCreated { path, at, hash } => {
                require_checkpoint(&anchors, at, "file-created checkpoint")?;
                require_file_present(&anchors, at, path, Some(hash), "file-created path")?;
            }
            ObservationKind::FileChanged {
                path,
                from,
                to,
                old,
                new,
            } => {
                require_checkpoint(&anchors, from, "file-changed source checkpoint")?;
                require_checkpoint(&anchors, to, "file-changed destination checkpoint")?;
                require_file_present(&anchors, from, path, Some(old), "file-changed source path")?;
                require_file_present(
                    &anchors,
                    to,
                    path,
                    Some(new),
                    "file-changed destination path",
                )?;
            }
            ObservationKind::FileDeleted {
                path,
                at,
                last_seen,
            } => {
                require_checkpoint(&anchors, at, "file-deleted checkpoint")?;
                require_checkpoint(&anchors, last_seen, "file-deleted last-seen checkpoint")?;
                require_file_present(
                    &anchors,
                    last_seen,
                    path,
                    None,
                    "file-deleted last-seen path",
                )?;
                require_file_absent(&anchors, at, path, "file-deleted path")?;
            }
            ObservationKind::Travel {
                from,
                to,
                escape,
                branch,
            } => {
                require_checkpoint_anchor(&anchors, from, "travel source")?;
                require_checkpoint_anchor(&anchors, to, "travel destination")?;
                require_checkpoint_anchor(&anchors, escape, "travel escape")?;
                require_branch(&anchors, branch, "travel branch")?;
            }
            ObservationKind::Risk { anchor, .. } => {
                if let Some(anchor) = anchor {
                    require_checkpoint_anchor(&anchors, anchor, "risk anchor")?;
                }
            }
            ObservationKind::ArchivePinned {
                branch, checkpoint, ..
            }
            | ObservationKind::ArchiveExported {
                branch, checkpoint, ..
            } => {
                require_branch_checkpoint(&anchors, branch, checkpoint, "archive checkpoint")?;
            }
            ObservationKind::Reveal { active_branch, .. } => {
                require_branch(&anchors, active_branch, "reveal active branch")?;
            }
            ObservationKind::Transcript { branch, .. } => {
                require_branch(&anchors, branch, "transcript branch")?;
            }
            ObservationKind::Verify { .. } => {}
        }
    }
    Ok(())
}

fn read_anchor_state(project: &Project) -> Result<AnchorState> {
    let mut anchors = AnchorState::default();
    for branch_name in list_branch_names(project)? {
        anchors.branches.insert(branch_name.clone());
        let branch = BranchId::new(branch_name.clone());
        for checkpoint_name in list_checkpoint_ids_for_branch(project, &branch)? {
            let checkpoint = CheckpointId::new(checkpoint_name.clone());
            anchors.checkpoints.insert(checkpoint_name.clone());
            anchors
                .branch_checkpoints
                .insert(checkpoint_ref(&branch, &checkpoint));
            anchors.manifests.insert(
                checkpoint_name,
                read_checkpoint_manifest(project, &branch, &checkpoint)?,
            );
        }
    }
    Ok(anchors)
}

fn require_branch(anchors: &AnchorState, branch: &BranchId, label: &str) -> Result<()> {
    if anchors.branches.contains(branch.as_str()) {
        return Ok(());
    }
    Err(TorporError::Integrity(format!(
        "missing intelligence branch anchor for {label}: {}",
        branch.as_str()
    )))
}

fn require_checkpoint(anchors: &AnchorState, checkpoint: &CheckpointId, label: &str) -> Result<()> {
    if anchors.checkpoints.contains(checkpoint.as_str()) {
        return Ok(());
    }
    Err(TorporError::Integrity(format!(
        "missing intelligence checkpoint anchor for {label}: {}",
        checkpoint.as_str()
    )))
}

fn require_branch_checkpoint(
    anchors: &AnchorState,
    branch: &BranchId,
    checkpoint: &CheckpointId,
    label: &str,
) -> Result<()> {
    require_branch(anchors, branch, label)?;
    let anchor = checkpoint_ref(branch, checkpoint);
    if anchors.branch_checkpoints.contains(&anchor) {
        return Ok(());
    }
    Err(TorporError::Integrity(format!(
        "missing intelligence checkpoint anchor for {label}: {anchor}"
    )))
}

fn require_checkpoint_anchor(anchors: &AnchorState, value: &str, label: &str) -> Result<()> {
    let parts: Vec<&str> = value.split('/').collect();
    match parts.as_slice() {
        [checkpoint] => require_checkpoint(anchors, &CheckpointId::new(*checkpoint), label),
        [branch, checkpoint] => require_branch_checkpoint(
            anchors,
            &BranchId::new(*branch),
            &CheckpointId::new(*checkpoint),
            label,
        ),
        _ => Err(TorporError::Integrity(format!(
            "invalid intelligence checkpoint anchor for {label}: {value:?}"
        ))),
    }
}

fn manifest_file<'a>(
    anchors: &'a AnchorState,
    checkpoint: &CheckpointId,
    path: &str,
) -> Result<Option<&'a CheckpointFile>> {
    let key = validate_intelligence_path(path)?;
    let manifest = anchors.manifests.get(checkpoint.as_str()).ok_or_else(|| {
        TorporError::Integrity(format!(
            "missing intelligence checkpoint anchor: {}",
            checkpoint.as_str()
        ))
    })?;
    Ok(manifest.files.iter().find(|file| file.path == key))
}

fn require_file_present(
    anchors: &AnchorState,
    checkpoint: &CheckpointId,
    path: &str,
    expected_hash: Option<&str>,
    label: &str,
) -> Result<()> {
    let Some(file) = manifest_file(anchors, checkpoint, path)? else {
        return Err(TorporError::Integrity(format!(
            "missing intelligence file state for {label}: {} at {}",
            validate_intelligence_path(path)?,
            checkpoint.as_str()
        )));
    };
    if let Some(expected_hash) = expected_hash {
        if file.hash != expected_hash {
            return Err(TorporError::Integrity(format!(
                "intelligence file hash mismatch for {label}: {} at {}",
                validate_intelligence_path(path)?,
                checkpoint.as_str()
            )));
        }
    }
    Ok(())
}

fn require_file_absent(
    anchors: &AnchorState,
    checkpoint: &CheckpointId,
    path: &str,
    label: &str,
) -> Result<()> {
    if manifest_file(anchors, checkpoint, path)?.is_none() {
        return Ok(());
    }
    Err(TorporError::Integrity(format!(
        "unexpected intelligence file state for {label}: {} at {}",
        validate_intelligence_path(path)?,
        checkpoint.as_str()
    )))
}

fn require_active_intelligence_store(project: &Project) -> Result<()> {
    let dir = intelligence_dir(project);
    if !dir.is_dir() {
        return Err(TorporError::Integrity(format!(
            "missing intelligence store: {}",
            dir.display()
        )));
    }
    let observations = observations_path(project);
    if !observations.is_file() {
        return Err(TorporError::Integrity(format!(
            "missing intelligence observations: {}",
            observations.display()
        )));
    }
    Ok(())
}

pub fn format_timestamp(timestamp: OffsetDateTime) -> Result<String> {
    timestamp.format(&Rfc3339).map_err(|error| {
        TorporError::Integrity(format!("intelligence timestamp format failed: {error}"))
    })
}
