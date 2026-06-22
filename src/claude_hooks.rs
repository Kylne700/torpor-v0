use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::json;

use crate::checkpoints::workspace_matches_latest_checkpoint;
use crate::project::{CheckpointMode, Project};
use crate::{Result, TorporError};

const STOP_REASON: &str = "Torpor is active and Claude changed workspace files since the latest \
checkpoint. If the current user task is fully complete, call the Torpor task-finished tool with a \
short factual message before stopping. If the task is incomplete or needs user input, say that \
clearly and stop without checkpointing yet.";

#[derive(Debug, Deserialize)]
struct HookInput {
    session_id: String,
    #[serde(default)]
    stop_hook_active: bool,
}

pub fn mark_dirty_from_stdin() -> Result<()> {
    let input = read_hook_input()?;
    let project = Project::discover()?;
    if checkpointing_enabled(&project)? {
        let path = dirty_path(&project, &input.session_id);
        let parent = path.parent().ok_or_else(|| {
            TorporError::Integrity("Claude hook dirty path has no parent".to_string())
        })?;
        fs::create_dir_all(parent)?;
        fs::write(path, "dirty\n")?;
    }

    print_allow();
    Ok(())
}

pub fn stop_from_stdin() -> Result<()> {
    let input = read_hook_input()?;
    let project = Project::discover()?;
    if !checkpointing_enabled(&project)? {
        print_allow();
        return Ok(());
    }

    let dirty_path = dirty_path(&project, &input.session_id);
    if input.stop_hook_active {
        clear_dirty(&dirty_path);
        print_allow();
        return Ok(());
    }

    if !dirty_path.is_file() {
        print_allow();
        return Ok(());
    }

    if workspace_matches_latest_checkpoint(&project)? {
        clear_dirty(&dirty_path);
        print_allow();
        return Ok(());
    }

    println!("{}", json!({ "decision": "block", "reason": STOP_REASON }));
    Ok(())
}

fn read_hook_input() -> Result<HookInput> {
    let mut raw = String::new();
    io::stdin().read_to_string(&mut raw)?;
    Ok(serde_json::from_str(&raw)?)
}

fn checkpointing_enabled(project: &Project) -> Result<bool> {
    match project.read_config() {
        Ok(config) => Ok(config.active && config.checkpoint_mode != CheckpointMode::Manual),
        Err(TorporError::ProjectInactive) => Ok(false),
        Err(error) => Err(error),
    }
}

fn dirty_path(project: &Project, session_id: &str) -> PathBuf {
    let session_hash = blake3::hash(session_id.as_bytes()).to_hex().to_string();
    project
        .torpor_dir
        .join("hooks/claude-code")
        .join(format!("{session_hash}.dirty"))
}

fn clear_dirty(path: &PathBuf) {
    let _ = fs::remove_file(path);
}

fn print_allow() {
    println!("{}", json!({ "continue": true, "suppressOutput": true }));
}
