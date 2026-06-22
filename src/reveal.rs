use crate::checkpoints::list_checkpoint_ids;
use crate::project::Project;
use crate::{Result, TorporError};

pub fn build_reveal(project: &Project) -> Result<String> {
    build_reveal_at_level(project, 5)
}

pub fn build_reveal_at_level(project: &Project, level: u8) -> Result<String> {
    if !(1..=5).contains(&level) {
        return Err(TorporError::InvalidRevealLevel(level));
    }

    project.ensure_active()?;
    let config = project.read_config()?;
    let checkpoint_ids = list_checkpoint_ids(project)?;

    let mut lines = vec![
        format!("Recovery evidence level {level}"),
        format!("active branch: {}", config.active_branch),
        format!("known checkpoints: {}", checkpoint_ids.len()),
    ];

    if level >= 2 {
        lines.push("checkpoint ids:".to_string());
        for checkpoint_id in checkpoint_ids.iter().take(20) {
            lines.push(format!("- {checkpoint_id}"));
        }
    }

    match crate::intelligence::record_reveal(project, level)
        .and_then(|()| crate::intelligence::intelligence_summary(project, level))
    {
        Ok(intelligence_lines) => lines.extend(intelligence_lines),
        Err(error) => lines.push(format!("intelligence unavailable: {error}")),
    }

    if level >= 3 {
        lines.push(
            "guidance: verify listed manifests and object hashes before restore.".to_string(),
        );
    }
    if level >= 4 {
        lines.push("guidance: compare branch graph events with checkpoint manifests.".to_string());
    }
    if level >= 5 {
        lines.push(
            "guidance: preserve .torpor and copy the workspace before manual recovery.".to_string(),
        );
    }

    Ok(lines.join("\n"))
}
