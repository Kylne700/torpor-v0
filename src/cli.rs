use clap::{Args, Parser, Subcommand};
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::branches::list_branch_names;
use crate::checkpoints::{
    create_checkpoint_with_priority, export_checkpoint_archive, list_checkpoint_ids,
    list_checkpoint_ids_for_branch, pin_checkpoint_archive, verify_project,
};
use crate::claude_hooks::{mark_dirty_from_stdin, stop_from_stdin};
use crate::codex::{ensure_supported_cli, run_supported_cli};
use crate::mcp::run_stdio_server;
use crate::project::{CheckpointMode, Project, effective_auto_checkpoint_priority};
use crate::restore::travel_to_checkpoint;
use crate::reveal::build_reveal_at_level;
use crate::types::{BranchId, CheckpointId, Priority};
use crate::zero::{create_zero_baseline, zero_status};
use crate::{Result, TorporError};

#[derive(Debug, Parser)]
#[command(name = "torpor")]
#[command(about = "Branch-aware time travel for AI coding sessions")]
pub struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    #[command(about = "Set up Torpor checkpointing for the current project")]
    Setup(SetupArgs),
    #[command(about = "Activate Torpor in the current project")]
    On,
    #[command(about = "Disable Torpor while keeping existing history")]
    Off,
    #[command(about = "Show the current Torpor project state")]
    Status,
    #[command(about = "Diagnose setup, storage paths, and next steps")]
    Doctor,
    #[command(about = "Run a supported agent CLI through Torpor transcript capture")]
    Run(RunArgs),
    #[command(about = "Create or inspect the trusted zero baseline")]
    Zero(ZeroArgs),
    #[command(about = "Save a verified checkpoint")]
    Save(SaveArgs),
    #[command(about = "Write a portable archive for a checkpoint without pinning it")]
    Export(ExportArgs),
    #[command(about = "Pin a portable workspace archive inside a checkpoint")]
    PinArchive(PinArchiveArgs),
    #[command(about = "Restore a checkpoint and continue on a new branch")]
    Travel(TravelArgs),
    #[command(about = "List timeline branches")]
    Branches,
    #[command(about = "List checkpoints in the active branch")]
    Checkpoints,
    #[command(about = "Show compact recovery evidence for the current branch")]
    Reveal(RevealArgs),
    #[command(about = "Analyze connected Torpor recovery evidence")]
    Analyze,
    #[command(about = "Show intelligence history for one project file")]
    FileHistory(FileHistoryArgs),
    #[command(about = "Inspect Torpor storage usage")]
    Storage(StorageArgs),
    #[command(about = "Verify stored checkpoints, graph metadata, and restore safety")]
    Verify,
    #[command(about = "Run the Torpor stdio MCP server")]
    Mcp,
    #[command(hide = true)]
    ClaudeHookMarkDirty,
    #[command(hide = true)]
    ClaudeHookStop,
}

#[derive(Debug, Args)]
pub struct SetupArgs {
    #[arg(long, help = "Checkpoint mode: manual, automatic, or hybrid")]
    pub mode: Option<String>,
    #[arg(long, help = "Default safety profile for checkpoint priority")]
    pub profile: Option<String>,
}

#[derive(Debug, Args)]
pub struct RunArgs {
    #[arg(help = "Agent CLI to run, such as codex or claude")]
    pub cli: String,
    #[arg(
        trailing_var_arg = true,
        allow_hyphen_values = true,
        help = "Arguments passed through to the wrapped CLI"
    )]
    pub args: Vec<String>,
}

#[derive(Debug, Args)]
pub struct SaveArgs {
    #[arg(long, default_value_t = 5, help = "Checkpoint priority from 1 to 5")]
    pub priority: u8,
    #[arg(help = "Short checkpoint message")]
    pub message: String,
}

#[derive(Debug, Args)]
pub struct ZeroArgs {
    #[command(subcommand)]
    pub command: ZeroCommand,
}

#[derive(Debug, Subcommand)]
pub enum ZeroCommand {
    #[command(about = "Create the first trusted zero baseline")]
    Create,
    #[command(about = "Show zero baseline status")]
    Status,
}

#[derive(Debug, Args)]
pub struct ExportArgs {
    #[arg(long, help = "Timeline branch containing the checkpoint")]
    pub branch: String,
    #[arg(long, help = "Checkpoint id to export, for example main-0001")]
    pub checkpoint: String,
    #[arg(long, help = "Output path for the portable .tar.zst archive")]
    pub archive: PathBuf,
}

#[derive(Debug, Args)]
pub struct PinArchiveArgs {
    #[arg(long, help = "Timeline branch containing the checkpoint")]
    pub branch: String,
    #[arg(long, help = "Checkpoint id to pin, for example main-0001")]
    pub checkpoint: String,
}

#[derive(Debug, Args)]
pub struct TravelArgs {
    #[arg(long, help = "Timeline branch to restore from")]
    pub branch: Option<String>,
    #[arg(long, help = "Checkpoint id to restore")]
    pub checkpoint: Option<String>,
}

#[derive(Debug, Args)]
pub struct RevealArgs {
    #[arg(long, default_value_t = 5, help = "Evidence level from 1 to 5")]
    pub level: u8,
}

#[derive(Debug, Args)]
pub struct FileHistoryArgs {
    #[arg(help = "Project-relative file path")]
    pub path: String,
}

#[derive(Debug, Args)]
pub struct StorageArgs {
    #[command(subcommand)]
    pub command: StorageCommand,
}

#[derive(Debug, Subcommand)]
pub enum StorageCommand {
    #[command(
        alias = "stats",
        about = "Report storage usage for Torpor objects and timelines"
    )]
    Report,
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    dispatch(cli)
}

pub fn dispatch(cli: Cli) -> Result<()> {
    if let Command::Mcp = cli.command {
        return run_stdio_server();
    }
    if let Command::ClaudeHookMarkDirty = cli.command {
        return mark_dirty_from_stdin();
    }
    if let Command::ClaudeHookStop = cli.command {
        return stop_from_stdin();
    }

    let project = crate::project::Project::discover()?;
    match cli.command {
        Command::On => {
            project.activate()?;
            println!("Torpor activated at {}", project.torpor_dir.display());
        }
        Command::Setup(args) => {
            let setup = resolve_setup(args)?;
            let config =
                project.configure_checkpointing(setup.mode, setup.auto_checkpoint_priority)?;
            println!("Torpor setup complete");
            println!("mode: {}", config.checkpoint_mode);
            println!(
                "auto checkpoint priority: {}",
                effective_auto_checkpoint_priority(&config)
            );
            println!("compression: {}", config.compression_enabled);
            println!("next: run `torpor doctor`, then `torpor save \"safe checkpoint\"`");
        }
        Command::Off => {
            project.set_active(false)?;
            println!(
                "Torpor disabled; history kept at {}",
                project.torpor_dir.display()
            );
        }
        Command::Status => {
            let config = project.read_config()?;
            println!("active: {}", config.active);
            println!("torpor dir: {}", project.torpor_dir.display());
            println!("active branch: {}", config.active_branch);
            println!("checkpoint mode: {}", config.checkpoint_mode);
            println!(
                "auto checkpoint priority: {}",
                effective_auto_checkpoint_priority(&config)
            );
            println!("storage format: v{}", config.storage_format_version);
        }
        Command::Doctor => {
            print_doctor(&project)?;
        }
        Command::Save(args) => {
            let checkpoint = create_checkpoint_with_priority(
                &project,
                Priority::new(args.priority)?,
                &args.message,
            )?;
            println!("checkpoint saved: {}", checkpoint.id.as_str());
        }
        Command::Zero(args) => match args.command {
            ZeroCommand::Create => {
                let zero = create_zero_baseline(&project)?;
                println!("zero baseline created: {}", zero.manifest.zero_id);
                println!(
                    "source checkpoint: {}/{}",
                    zero.manifest.source_branch.as_str(),
                    zero.manifest.source_checkpoint.as_str()
                );
                println!("files: {}", zero.manifest.file_count);
                println!("logical size: {} bytes", zero.manifest.logical_size);
                println!("merkle root: {}", zero.manifest.merkle_root);
            }
            ZeroCommand::Status => match zero_status(&project)? {
                Some(zero) => {
                    println!("zero id: {}", zero.zero_id);
                    println!(
                        "source checkpoint: {}/{}",
                        zero.source_branch.as_str(),
                        zero.source_checkpoint.as_str()
                    );
                    println!("files: {}", zero.file_count);
                    println!("logical size: {} bytes", zero.logical_size);
                    println!("merkle root: {}", zero.merkle_root);
                    println!("status: verified");
                }
                None => {
                    println!("zero baseline: missing");
                    println!("next: run `torpor zero create`");
                }
            },
        },
        Command::Export(args) => {
            export_checkpoint_archive(
                &project,
                BranchId::new(args.branch),
                CheckpointId::new(args.checkpoint),
                &args.archive,
            )?;
            println!("archive exported: {}", args.archive.display());
        }
        Command::PinArchive(args) => {
            pin_checkpoint_archive(
                &project,
                BranchId::new(args.branch.clone()),
                CheckpointId::new(args.checkpoint.clone()),
            )?;
            println!(
                "archive pinned: {}/{}/workspace.tar.zst",
                args.branch, args.checkpoint
            );
        }
        Command::Run(args) => {
            ensure_supported_cli(&args.cli)?;
            let code = run_supported_cli(&project, &args.cli, args.args)?;
            std::process::exit(code);
        }
        Command::Verify => {
            let count = verify_project(&project)?;
            println!("verification passed: {count} checkpoint(s)");
        }
        Command::Branches => {
            for branch in list_branch_names(&project)? {
                println!("{branch}");
            }
        }
        Command::Checkpoints => {
            for checkpoint in list_checkpoint_ids(&project)? {
                println!("{checkpoint}");
            }
        }
        Command::Reveal(args) => {
            println!("{}", build_reveal_at_level(&project, args.level)?);
        }
        Command::Analyze => {
            println!("{}", crate::intelligence::analyze(&project)?);
        }
        Command::FileHistory(args) => {
            println!(
                "{}",
                crate::intelligence::file_history(&project, &args.path)?
            );
        }
        Command::Storage(args) => match args.command {
            StorageCommand::Report => {
                let config = project.read_config()?;
                println!("storage profile: {}", config.storage_profile);
                println!("storage format version: {}", config.storage_format_version);
                println!("payload accounting: phase 1 skeleton");
            }
        },
        Command::Travel(args) => {
            let (branch, checkpoint) = resolve_travel_target(&project, args)?;
            let result = travel_to_checkpoint(
                &project,
                BranchId::new(branch),
                CheckpointId::new(checkpoint),
            )?;
            println!("travel complete");
            println!(
                "restored checkpoint: {}/{}",
                result.target_branch.as_str(),
                result.target_checkpoint.as_str()
            );
            println!(
                "escape checkpoint: {}/{}",
                result.escape_branch.as_str(),
                result.escape_checkpoint.as_str()
            );
            println!("new branch: {}", result.new_branch.id.as_str());
        }
        Command::Mcp => unreachable!("handled before project discovery"),
        Command::ClaudeHookMarkDirty | Command::ClaudeHookStop => {
            unreachable!("handled before project discovery")
        }
    }
    Ok(())
}

#[derive(Debug)]
struct ResolvedSetup {
    mode: CheckpointMode,
    auto_checkpoint_priority: u8,
}

fn print_doctor(project: &Project) -> Result<()> {
    println!("project root: {}", project.root.display());
    println!("torpor dir: {}", project.torpor_dir.display());

    match project.read_config() {
        Ok(config) => {
            println!("config: present");
            println!("active: {}", config.active);
            println!("active branch: {}", config.active_branch);
            println!("checkpoint mode: {}", config.checkpoint_mode);
            println!(
                "auto checkpoint priority: {}",
                effective_auto_checkpoint_priority(&config)
            );
            println!(
                "escape checkpoint priority: {}",
                config.escape_checkpoint_priority
            );
            println!("storage format: v{}", config.storage_format_version);
            println!("compression: {}", config.compression_enabled);
            print_path_state(
                "graph events",
                &project.torpor_dir.join("graph/events.jsonl"),
            );
            print_path_state(
                "graph timelines",
                &project.torpor_dir.join("graph/timelines.jsonl"),
            );
            print_path_state("object packs", &project.torpor_dir.join("objects/packs"));
            print_path_state(
                "active backups",
                &project
                    .torpor_dir
                    .join("timelines")
                    .join(&config.active_branch)
                    .join("backups"),
            );
            if config.active {
                println!("next: run `torpor save \"safe checkpoint\"` or `torpor verify`");
            } else {
                println!("next: run `torpor on` or `torpor setup` to reactivate");
            }
        }
        Err(TorporError::ProjectInactive) => {
            println!("config: missing");
            println!("active: false");
            print_path_state("torpor dir", &project.torpor_dir);
            println!("next: run `torpor setup`");
        }
        Err(error) => return Err(error),
    }

    Ok(())
}

fn print_path_state(label: &str, path: &Path) {
    let state = if path.exists() { "ok" } else { "missing" };
    println!("{label}: {state} ({})", path.display());
}

fn resolve_setup(args: SetupArgs) -> Result<ResolvedSetup> {
    let mode = match args.mode {
        Some(mode) => CheckpointMode::from_str(&mode)?,
        None => prompt_mode()?,
    };
    let profile = args.profile.unwrap_or_else(|| "safe".to_string());
    Ok(ResolvedSetup {
        mode,
        auto_checkpoint_priority: priority_for_profile(&profile)?,
    })
}

fn prompt_mode() -> Result<CheckpointMode> {
    if !io::stdin().is_terminal() {
        return Ok(CheckpointMode::Hybrid);
    }
    println!("How should Torpor save checkpoints?");
    println!("  manual    - save only when you ask");
    println!("  automatic - save after every completed agent task");
    println!(
        "  hybrid    - recommended: auto-save normal tasks, manual saves for important moments"
    );
    let answer = prompt("mode [hybrid]: ")?;
    if answer.trim().is_empty() {
        Ok(CheckpointMode::Hybrid)
    } else {
        CheckpointMode::from_str(&answer)
    }
}

fn prompt(label: &str) -> Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer.trim().to_string())
}

fn priority_for_profile(profile: &str) -> Result<u8> {
    match profile.trim().to_ascii_lowercase().as_str() {
        "safe" | "s" => Ok(5),
        "balanced" | "b" => Ok(4),
        "light" | "l" => Ok(3),
        value => Err(crate::TorporError::Integrity(format!(
            "invalid setup profile {value:?}; expected safe, balanced, or light"
        ))),
    }
}

fn resolve_travel_target(project: &Project, args: TravelArgs) -> Result<(String, String)> {
    match (args.branch, args.checkpoint) {
        (Some(branch), Some(checkpoint)) => Ok((branch, checkpoint)),
        (branch, checkpoint) => {
            if !io::stdin().is_terminal() {
                return Err(crate::TorporError::Integrity(
                    "travel requires --branch and --checkpoint when stdin is not interactive"
                        .to_string(),
                ));
            }

            let branch = match branch {
                Some(branch) => branch,
                None => pick_branch(project)?,
            };
            let checkpoint = match checkpoint {
                Some(checkpoint) => checkpoint,
                None => pick_checkpoint(project, &branch)?,
            };
            Ok((branch, checkpoint))
        }
    }
}

fn pick_branch(project: &Project) -> Result<String> {
    let branches = list_branch_names(project)?;
    if branches.is_empty() {
        return Err(crate::TorporError::Integrity(
            "no timeline branches are available".to_string(),
        ));
    }

    choose("timeline branch", &branches)
}

fn pick_checkpoint(project: &Project, branch: &str) -> Result<String> {
    let checkpoints = list_checkpoint_ids_for_branch(project, &BranchId::new(branch))?;
    if checkpoints.is_empty() {
        return Err(crate::TorporError::Integrity(format!(
            "no checkpoints are available for branch {branch}"
        )));
    }

    choose("checkpoint", &checkpoints)
}

fn choose(label: &str, values: &[String]) -> Result<String> {
    println!("Choose {label}:");
    for (index, value) in values.iter().enumerate() {
        println!("  {}. {}", index + 1, value);
    }
    let answer = prompt(&format!("{label} [1]: "))?;
    if answer.is_empty() {
        return Ok(values[0].clone());
    }
    if let Ok(index) = answer.parse::<usize>()
        && (1..=values.len()).contains(&index)
    {
        return Ok(values[index - 1].clone());
    }
    if values.iter().any(|value| value == &answer) {
        return Ok(answer);
    }

    Err(crate::TorporError::Integrity(format!(
        "invalid {label} selection {answer:?}"
    )))
}
