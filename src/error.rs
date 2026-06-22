use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum TorporError {
    #[error("project is not activated; run `torpor on` first")]
    ProjectInactive,

    #[error("could not locate project root from {0}")]
    ProjectRootNotFound(PathBuf),

    #[error("invalid priority {0}; expected 1 through 5")]
    InvalidPriority(u8),

    #[error("invalid reveal level {0}; expected 1 through 5")]
    InvalidRevealLevel(u8),

    #[error("integrity verification failed: {0}")]
    Integrity(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("toml decode error: {0}")]
    TomlDecode(#[from] toml::de::Error),

    #[error("toml encode error: {0}")]
    TomlEncode(#[from] toml::ser::Error),
}

pub type Result<T> = std::result::Result<T, TorporError>;
