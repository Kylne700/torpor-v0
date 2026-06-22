use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    schemars, tool, tool_handler, tool_router,
};
use serde::Deserialize;

use crate::TorporError;
use crate::branches::list_branch_names;
use crate::checkpoints::{create_checkpoint_with_priority, list_checkpoint_ids, verify_project};
use crate::project::{CheckpointMode, Project, effective_auto_checkpoint_priority};
use crate::restore::travel_to_checkpoint;
use crate::types::{BranchId, CheckpointId, Priority};

pub fn run_stdio_server() -> crate::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let service = TorporMcpServer::new()
            .serve(rmcp::transport::stdio())
            .await
            .map_err(mcp_error)?;
        service.waiting().await.map_err(mcp_error)?;
        Ok(())
    })
}

fn mcp_error(error: impl std::fmt::Display) -> TorporError {
    TorporError::Integrity(format!("mcp server failed: {error}"))
}

#[derive(Debug, Clone)]
struct TorporMcpServer {
    tool_router: ToolRouter<Self>,
}

#[tool_handler(
    router = self.tool_router,
    name = "torpor",
    version = "0.1.0",
    instructions = "Local branch-aware time travel tools for AI coding sessions."
)]
impl ServerHandler for TorporMcpServer {}

#[tool_router(router = tool_router)]
impl TorporMcpServer {
    fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
        }
    }

    #[tool(description = "Show Torpor activation state and active timeline branch.")]
    fn torpor_status(&self) -> std::result::Result<String, String> {
        let project = project()?;
        let config = project.read_config().map_err(to_tool_error)?;
        Ok(format!(
            "active: {}\nactive branch: {}\ncheckpoint mode: {}\nauto checkpoint priority: {}\nroot: {}",
            config.active,
            config.active_branch,
            config.checkpoint_mode,
            effective_auto_checkpoint_priority(&config),
            project.root.display()
        ))
    }

    #[tool(description = "Save a Torpor checkpoint. Optional priority 1-5 defaults to 5.")]
    fn torpor_save_checkpoint(
        &self,
        Parameters(args): Parameters<SaveCheckpointArgs>,
    ) -> std::result::Result<String, String> {
        let project = project()?;
        let priority = args.priority.unwrap_or(5);
        let checkpoint = create_checkpoint_with_priority(
            &project,
            Priority::new(priority).map_err(to_tool_error)?,
            &args.message,
        )
        .map_err(to_tool_error)?;
        Ok(format!(
            "checkpoint saved: {}/{}",
            checkpoint.branch_id.as_str(),
            checkpoint.id.as_str()
        ))
    }

    #[tool(
        description = "Mark the current AI task as fully complete and save a Torpor checkpoint from inside the agent session. Optional priority defaults to the configured level, normally 5."
    )]
    fn torpor_task_finished(
        &self,
        Parameters(args): Parameters<TaskFinishedArgs>,
    ) -> std::result::Result<String, String> {
        let project = project()?;
        let config = project.read_config().map_err(to_tool_error)?;
        if config.checkpoint_mode == CheckpointMode::Manual {
            return Ok(
                "manual mode: task finished noted; no checkpoint saved. Use `$torpor save <message>` when you want a checkpoint."
                    .to_string(),
            );
        }

        let message = args
            .message
            .unwrap_or_else(|| "task finished checkpoint".to_string());
        let priority = args
            .priority
            .unwrap_or(effective_auto_checkpoint_priority(&config));
        let checkpoint = create_checkpoint_with_priority(
            &project,
            Priority::new(priority).map_err(to_tool_error)?,
            &message,
        )
        .map_err(to_tool_error)?;
        Ok(format!(
            "task finished checkpoint saved: {}/{}\nmode: {}\npriority: {}",
            checkpoint.branch_id.as_str(),
            checkpoint.id.as_str(),
            config.checkpoint_mode,
            priority
        ))
    }

    #[tool(description = "List Torpor timeline branches.")]
    fn torpor_list_branches(&self) -> std::result::Result<String, String> {
        let project = project()?;
        let branches = list_branch_names(&project).map_err(to_tool_error)?;
        Ok(join_lines(branches))
    }

    #[tool(description = "List Torpor checkpoint ids.")]
    fn torpor_list_checkpoints(&self) -> std::result::Result<String, String> {
        let project = project()?;
        let checkpoints = list_checkpoint_ids(&project).map_err(to_tool_error)?;
        Ok(join_lines(checkpoints))
    }

    #[tool(
        description = "Verify Torpor stored history, manifests, chunks, packs, and branch lineage."
    )]
    fn torpor_verify(&self) -> std::result::Result<String, String> {
        let project = project()?;
        let count = verify_project(&project).map_err(to_tool_error)?;
        Ok(format!("verification passed: {count} checkpoint(s)"))
    }

    #[tool(description = "Reveal recovery evidence. Optional level 1-5 defaults to 5.")]
    fn torpor_reveal(
        &self,
        Parameters(args): Parameters<RevealArgs>,
    ) -> std::result::Result<String, String> {
        let project = project()?;
        crate::reveal::build_reveal_at_level(&project, args.level.unwrap_or(5))
            .map_err(to_tool_error)
    }

    #[tool(description = "Analyze connected Torpor recovery evidence.")]
    fn torpor_analyze(&self) -> std::result::Result<String, String> {
        let project = project()?;
        crate::intelligence::analyze(&project).map_err(to_tool_error)
    }

    #[tool(description = "Show intelligence history for one project file.")]
    fn torpor_file_history(
        &self,
        Parameters(args): Parameters<FileHistoryArgs>,
    ) -> std::result::Result<String, String> {
        let project = project()?;
        crate::intelligence::file_history(&project, &args.path).map_err(to_tool_error)
    }

    #[tool(
        description = "Travel to a checkpoint. Requires confirm=true because it restores workspace files."
    )]
    fn torpor_travel(
        &self,
        Parameters(args): Parameters<TravelArgs>,
    ) -> std::result::Result<String, String> {
        if !args.confirm {
            return Err(
                "torpor_travel requires confirm = true because it restores workspace files"
                    .to_string(),
            );
        }

        let project = project()?;
        let result = travel_to_checkpoint(
            &project,
            BranchId::new(args.branch),
            CheckpointId::new(args.checkpoint),
        )
        .map_err(to_tool_error)?;
        Ok(format!(
            "travel complete\nrestored checkpoint: {}/{}\nescape checkpoint: {}/{}\nnew branch: {}",
            result.target_branch.as_str(),
            result.target_checkpoint.as_str(),
            result.escape_branch.as_str(),
            result.escape_checkpoint.as_str(),
            result.new_branch.id.as_str()
        ))
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct SaveCheckpointArgs {
    priority: Option<u8>,
    message: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct TaskFinishedArgs {
    priority: Option<u8>,
    message: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct RevealArgs {
    level: Option<u8>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct FileHistoryArgs {
    path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct TravelArgs {
    branch: String,
    checkpoint: String,
    confirm: bool,
}

fn project() -> std::result::Result<Project, String> {
    Project::discover().map_err(to_tool_error)
}

fn to_tool_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn join_lines(values: Vec<String>) -> String {
    if values.is_empty() {
        "(none)".to_string()
    } else {
        values.join("\n")
    }
}
