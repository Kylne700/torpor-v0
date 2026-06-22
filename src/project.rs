use std::fmt;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::graph::Graph;
use crate::types::EventKind;
use crate::{Result, TorporError};

#[derive(Debug, Clone)]
pub struct Project {
    pub root: PathBuf,
    pub torpor_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub active: bool,
    pub active_branch: String,
    #[serde(default = "default_auto_checkpoint_priority")]
    pub escape_checkpoint_priority: u8,
    pub compression_enabled: bool,
    #[serde(default)]
    pub storage_profile: StorageProfile,
    #[serde(default = "default_storage_format_version")]
    pub storage_format_version: u32,
    #[serde(default)]
    pub checkpoint_mode: CheckpointMode,
    #[serde(default = "default_auto_checkpoint_priority")]
    pub auto_checkpoint_priority: u8,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckpointMode {
    Manual,
    Automatic,
    #[default]
    Hybrid,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageProfile {
    #[default]
    MaxSafe,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            active: true,
            active_branch: "main".to_string(),
            escape_checkpoint_priority: 5,
            compression_enabled: true,
            storage_profile: StorageProfile::MaxSafe,
            storage_format_version: default_storage_format_version(),
            checkpoint_mode: CheckpointMode::Hybrid,
            auto_checkpoint_priority: default_auto_checkpoint_priority(),
        }
    }
}

impl fmt::Display for CheckpointMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = match self {
            Self::Manual => "manual",
            Self::Automatic => "automatic",
            Self::Hybrid => "hybrid",
        };
        formatter.write_str(value)
    }
}

impl fmt::Display for StorageProfile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = match self {
            Self::MaxSafe => "maxsafe",
        };
        formatter.write_str(value)
    }
}

impl FromStr for CheckpointMode {
    type Err = TorporError;

    fn from_str(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "manual" | "m" => Ok(Self::Manual),
            "automatic" | "auto" | "a" => Ok(Self::Automatic),
            "hybrid" | "h" => Ok(Self::Hybrid),
            value => Err(TorporError::Integrity(format!(
                "invalid checkpoint mode {value:?}; expected manual, automatic, or hybrid"
            ))),
        }
    }
}

pub fn default_auto_checkpoint_priority() -> u8 {
    5
}

pub fn default_storage_format_version() -> u32 {
    2
}

pub fn effective_auto_checkpoint_priority(config: &Config) -> u8 {
    config.auto_checkpoint_priority
}

impl Project {
    pub fn at(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref().to_path_buf();
        Self {
            torpor_dir: root.join(".torpor"),
            root,
        }
    }

    pub fn discover() -> Result<Self> {
        let current_dir = std::env::current_dir()?;
        for candidate in current_dir.ancestors() {
            if candidate.join(".torpor").is_dir() {
                return Ok(Self::at(candidate));
            }
        }

        Ok(Self::at(current_dir))
    }

    pub fn config_path(&self) -> PathBuf {
        self.torpor_dir.join("config.toml")
    }

    pub fn read_config(&self) -> Result<Config> {
        let raw = match fs::read_to_string(self.config_path()) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(TorporError::ProjectInactive);
            }
            Err(error) => return Err(error.into()),
        };
        Ok(toml::from_str(&raw)?)
    }

    pub fn ensure_active(&self) -> Result<()> {
        let config = self.read_config()?;
        if config.active {
            Ok(())
        } else {
            Err(TorporError::ProjectInactive)
        }
    }

    pub fn write_config(&self, config: &Config) -> Result<()> {
        fs::write(self.config_path(), toml::to_string_pretty(config)?)?;
        Ok(())
    }

    pub fn activate(&self) -> Result<()> {
        fs::create_dir_all(self.torpor_dir.join("graph/metadata-redundant"))?;
        fs::create_dir_all(self.torpor_dir.join("objects/chunks"))?;
        fs::create_dir_all(self.torpor_dir.join("objects/packs"))?;
        fs::create_dir_all(self.torpor_dir.join("objects/indexes"))?;
        fs::create_dir_all(self.torpor_dir.join("timelines/main/changes"))?;
        fs::create_dir_all(self.torpor_dir.join("timelines/main/backups"))?;
        fs::create_dir_all(self.torpor_dir.join("timelines/main/sessions"))?;
        fs::create_dir_all(self.torpor_dir.join("timelines/main/summaries"))?;
        let mut config = match self.read_config() {
            Ok(config) => config,
            Err(TorporError::ProjectInactive) => Config::default(),
            Err(error) => return Err(error),
        };
        config.active = true;
        self.write_config(&config)?;
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.torpor_dir.join("graph/events.jsonl"))?;
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.torpor_dir.join("graph/timelines.jsonl"))?;
        crate::intelligence::initialize(self)?;
        Graph::open(self)?.append(EventKind::ProjectActivated)?;
        Ok(())
    }

    pub fn set_active(&self, active: bool) -> Result<()> {
        let mut config = self.read_config()?;
        config.active = active;
        self.write_config(&config)
    }

    pub fn configure_checkpointing(
        &self,
        mode: CheckpointMode,
        auto_checkpoint_priority: u8,
    ) -> Result<Config> {
        self.activate()?;
        let mut config = self.read_config()?;
        config.checkpoint_mode = mode;
        config.auto_checkpoint_priority = auto_checkpoint_priority;
        config.compression_enabled = true;
        self.write_config(&config)?;
        Ok(config)
    }
}
