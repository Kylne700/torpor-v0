use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::Result;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileEntry {
    pub relative_path: String,
    pub absolute_path: PathBuf,
    pub len: u64,
    pub content_hash: String,
}

pub fn scan_workspace(root: &Path) -> Result<Vec<FileEntry>> {
    let root = root.canonicalize()?;
    let mut entries = Vec::new();
    for entry in WalkDir::new(&root).into_iter().filter_entry(|entry| {
        entry
            .file_name()
            .to_str()
            .map(|name| name != ".torpor" && name != ".git")
            .unwrap_or(true)
    }) {
        let entry = entry.map_err(std::io::Error::other)?;
        if !entry.file_type().is_file() {
            continue;
        }
        let absolute_path = entry.path().to_path_buf();
        let relative_path = absolute_path
            .strip_prefix(&root)
            .expect("walkdir entries are yielded from the canonical scan root");
        let relative_path = normalize_relative_path(relative_path)?;
        let bytes = fs::read(&absolute_path)?;
        entries.push(FileEntry {
            relative_path,
            absolute_path,
            len: bytes.len() as u64,
            content_hash: blake3::hash(&bytes).to_hex().to_string(),
        });
    }
    entries.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(entries)
}

fn normalize_relative_path(path: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        let Component::Normal(part) = component else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "workspace relative path contains an unsupported component: {}",
                    path.display()
                ),
            )
            .into());
        };
        let part = part.to_str().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "workspace relative path is not valid UTF-8: {}",
                    path.display()
                ),
            )
        })?;
        parts.push(part);
    }
    Ok(parts.join("/"))
}
