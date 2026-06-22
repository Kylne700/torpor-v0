use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;

use time::OffsetDateTime;
use uuid::Uuid;

use crate::Result;
use crate::project::Project;
use crate::types::{BranchId, Event, EventKind};

pub struct Graph {
    events_path: PathBuf,
}

impl Graph {
    pub fn open(project: &Project) -> Result<Self> {
        Ok(Self {
            events_path: project.torpor_dir.join("graph/events.jsonl"),
        })
    }

    pub fn append(&self, kind: EventKind) -> Result<Event> {
        self.append_for_branch(None, kind)
    }

    pub fn append_for_branch(&self, branch_id: Option<BranchId>, kind: EventKind) -> Result<Event> {
        let event = Event {
            id: Uuid::new_v4().to_string(),
            timestamp: OffsetDateTime::now_utc(),
            branch_id,
            kind,
        };
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.events_path)?;
        writeln!(file, "{}", serde_json::to_string(&event)?)?;
        Ok(event)
    }

    pub fn read_events(&self) -> Result<Vec<Event>> {
        if !self.events_path.exists() {
            return Ok(Vec::new());
        }
        let file = fs::File::open(&self.events_path)?;
        let reader = BufReader::new(file);
        let mut events = Vec::new();
        for line in reader.lines() {
            let line = line?;
            if !line.trim().is_empty() {
                events.push(serde_json::from_str(&line)?);
            }
        }
        Ok(events)
    }
}
