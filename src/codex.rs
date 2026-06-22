use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use serde_json::json;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use crate::branches::storage_safe_active_branch_id;
use crate::project::Project;
use crate::{Result, TorporError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportedCli {
    Codex,
    Claude,
}

impl SupportedCli {
    pub fn command(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }
}

pub fn supported_cli(name: &str) -> Result<SupportedCli> {
    match name.trim().to_ascii_lowercase().as_str() {
        "codex" => Ok(SupportedCli::Codex),
        "claude" | "claude-code" => Ok(SupportedCli::Claude),
        _ => Err(TorporError::Integrity(format!(
            "unsupported wrapped cli: {name}"
        ))),
    }
}

pub fn ensure_supported_cli(name: &str) -> Result<()> {
    supported_cli(name).map(|_| ())
}

pub fn codex_command_args(args: Vec<String>) -> Vec<String> {
    args
}

pub fn run_codex(args: Vec<String>) -> Result<i32> {
    let project = Project::discover()?;
    run_supported_cli(&project, "codex", args)
}

pub fn run_supported_cli(project: &Project, name: &str, args: Vec<String>) -> Result<i32> {
    project.ensure_active()?;
    let cli = supported_cli(name)?;
    let session = SessionRecorder::open(project, cli, &args)?;
    let code = run_cli_with_transcript(project, cli, args, session)?;
    Ok(code)
}

fn run_cli_with_transcript(
    project: &Project,
    cli: SupportedCli,
    args: Vec<String>,
    session: SessionRecorder,
) -> Result<i32> {
    let pty_system = native_pty_system();
    let pair = pty_system.openpty(terminal_size()).map_err(pty_error)?;
    let mut command = CommandBuilder::new(cli.command());
    command.args(args.iter());
    command.cwd(&project.root);

    let mut child = pair.slave.spawn_command(command).map_err(pty_error)?;
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader().map_err(pty_error)?;
    let reader_session = session.clone();
    let reader_handle = thread::spawn(move || {
        let mut stdout = io::stdout();
        let mut buffer = [0_u8; 8192];
        loop {
            let read = match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(_) => break,
            };
            let _ = stdout.write_all(&buffer[..read]);
            let _ = stdout.flush();
            reader_session.output(&String::from_utf8_lossy(&buffer[..read]));
        }
    });

    let mut writer = pair.master.take_writer().map_err(pty_error)?;
    let writer_session = session.clone();
    thread::spawn(move || {
        let mut stdin = io::stdin();
        let mut buffer = [0_u8; 8192];
        loop {
            let read = match stdin.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(_) => break,
            };
            if writer.write_all(&buffer[..read]).is_err() {
                break;
            }
            let _ = writer.flush();
            writer_session.input(&String::from_utf8_lossy(&buffer[..read]));
        }
    });

    let status = child.wait()?;
    let code = status.exit_code() as i32;
    let signal = status.signal().map(str::to_string);
    session.finish(code, signal);
    let _ = reader_handle.join();
    Ok(code)
}

fn terminal_size() -> PtySize {
    PtySize {
        rows: read_terminal_dimension("LINES", 24),
        cols: read_terminal_dimension("COLUMNS", 80),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn read_terminal_dimension(name: &str, fallback: u16) -> u16 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(fallback)
}

#[derive(Clone)]
struct SessionRecorder {
    path: PathBuf,
    file: Arc<Mutex<File>>,
}

impl SessionRecorder {
    fn open(project: &Project, cli: SupportedCli, args: &[String]) -> Result<Self> {
        let config = project.read_config()?;
        let branch_id = storage_safe_active_branch_id(&config.active_branch)?;
        let sessions_dir = project
            .torpor_dir
            .join("timelines")
            .join(branch_id.as_str())
            .join("sessions");
        fs::create_dir_all(&sessions_dir)?;

        let path = sessions_dir.join(format!(
            "{}-{}-{}.jsonl",
            timestamp_for_filename(),
            cli.label(),
            Uuid::new_v4().simple()
        ));
        let file = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(&path)?;
        let recorder = Self {
            path,
            file: Arc::new(Mutex::new(file)),
        };
        recorder.try_event(json!({
            "type": "session_started",
            "timestamp": timestamp(),
            "cli": cli.label(),
            "command": cli.command(),
            "args": args,
            "cwd": project.root.display().to_string(),
            "transcript_path": recorder.path.display().to_string()
        }))?;
        Ok(recorder)
    }

    fn input(&self, text: &str) {
        self.event(json!({
            "type": "input",
            "timestamp": timestamp(),
            "text": text
        }));
    }

    fn output(&self, text: &str) {
        self.event(json!({
            "type": "output",
            "timestamp": timestamp(),
            "stream": "pty",
            "text": text
        }));
    }

    fn finish(&self, exit_code: i32, signal: Option<String>) {
        self.event(json!({
            "type": "session_finished",
            "timestamp": timestamp(),
            "exit_code": exit_code,
            "signal": signal
        }));
    }

    fn event(&self, event: serde_json::Value) {
        let _ = self.try_event(event);
    }

    fn try_event(&self, event: serde_json::Value) -> Result<()> {
        let Ok(mut file) = self.file.lock() else {
            return Err(TorporError::Integrity(
                "session transcript writer lock was poisoned".to_string(),
            ));
        };
        writeln!(file, "{event}")?;
        file.flush()?;
        Ok(())
    }
}

fn timestamp() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| OffsetDateTime::now_utc().unix_timestamp().to_string())
}

fn timestamp_for_filename() -> String {
    timestamp().replace([':', '-', '.'], "")
}

fn pty_error(error: impl std::fmt::Display) -> TorporError {
    TorporError::Integrity(format!("cli wrapper failed: {error}"))
}
