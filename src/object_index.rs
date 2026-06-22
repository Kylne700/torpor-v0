use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::pack_store::{
    ChunkPackIndex, ChunkPackRef, read_verified_chunk_from_pack, read_verified_chunk_pack_index,
};
use crate::{Result, TorporError};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkLocator {
    pub chunk_id: String,
    pub pack_id: String,
    pub index_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocatedChunk {
    pub pack_id: String,
    pub bytes: Vec<u8>,
}

pub fn append_chunk_locators(locator_path: &Path, index: &ChunkPackIndex) -> Result<()> {
    index.verify_integrity()?;
    ensure_parent_dir(locator_path)?;

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(locator_path)?;
    for locator in locators_for_index(index) {
        serde_json::to_writer(&mut file, &locator)?;
        file.write_all(b"\n")?;
    }
    file.sync_all()?;
    Ok(())
}

pub fn rebuild_chunk_locators(packs_dir: &Path, locator_path: &Path) -> Result<Vec<ChunkLocator>> {
    ensure_parent_dir(locator_path)?;

    let locators = rebuilt_locators_from_pack_indexes(packs_dir)?;
    let temp_path = temp_locator_path(locator_path);
    let result = publish_locators_atomically(&temp_path, locator_path, &locators);
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result?;
    Ok(locators)
}

pub fn read_verified_chunk_with_locator(
    packs_dir: &Path,
    locator_path: &Path,
    chunk_id: &str,
) -> Result<LocatedChunk> {
    validate_hash_id("chunk id", chunk_id)?;

    if let Some(located) = read_from_locator_candidates(packs_dir, locator_path, chunk_id)? {
        return Ok(located);
    }

    rebuild_chunk_locators(packs_dir, locator_path)?;
    if let Some(located) = read_from_locator_candidates(packs_dir, locator_path, chunk_id)? {
        return Ok(located);
    }

    Err(TorporError::Integrity(format!(
        "verified chunk locator missing chunk {chunk_id}"
    )))
}

fn read_from_locator_candidates(
    packs_dir: &Path,
    locator_path: &Path,
    chunk_id: &str,
) -> Result<Option<LocatedChunk>> {
    for pack_id in locator_candidate_pack_ids(locator_path, chunk_id)? {
        let pack = chunk_pack_ref(packs_dir, &pack_id);
        match read_verified_chunk_from_pack(&pack, chunk_id) {
            Ok(bytes) => return Ok(Some(LocatedChunk { pack_id, bytes })),
            Err(TorporError::Integrity(message))
                if message.contains("missing from chunk pack index") =>
            {
                continue;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

fn locator_candidate_pack_ids(locator_path: &Path, chunk_id: &str) -> Result<Vec<String>> {
    let file = match File::open(locator_path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };

    let mut pack_ids = BTreeSet::new();
    for line in BufReader::new(file).lines() {
        let line = line?;
        let Ok(locator) = serde_json::from_str::<ChunkLocator>(&line) else {
            continue;
        };
        if locator.chunk_id != chunk_id {
            continue;
        }
        if validate_locator(&locator).is_err() {
            continue;
        }
        pack_ids.insert(locator.pack_id);
    }

    Ok(pack_ids.into_iter().collect())
}

fn rebuilt_locators_from_pack_indexes(packs_dir: &Path) -> Result<Vec<ChunkLocator>> {
    let mut locators = BTreeSet::new();
    let entries = match fs::read_dir(packs_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Vec::new());
        }
        Err(error) => return Err(error.into()),
    };

    let mut index_paths = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.ends_with(".index.json") {
            index_paths.push(path);
        }
    }
    index_paths.sort();

    for path in index_paths {
        let index = read_verified_chunk_pack_index(&path)?;
        for locator in locators_for_index(&index) {
            locators.insert(locator);
        }
    }

    Ok(locators.into_iter().collect())
}

fn locators_for_index(index: &ChunkPackIndex) -> Vec<ChunkLocator> {
    index
        .chunks
        .iter()
        .map(|chunk| ChunkLocator {
            chunk_id: chunk.id.clone(),
            pack_id: index.pack_id.clone(),
            index_hash: index.index_hash.clone(),
        })
        .collect()
}

fn publish_locators_atomically(
    temp_path: &Path,
    locator_path: &Path,
    locators: &[ChunkLocator],
) -> Result<()> {
    let mut file = File::create(temp_path)?;
    for locator in locators {
        serde_json::to_writer(&mut file, locator)?;
        file.write_all(b"\n")?;
    }
    file.sync_all()?;
    drop(file);
    fs::rename(temp_path, locator_path)?;
    Ok(())
}

fn chunk_pack_ref(packs_dir: &Path, pack_id: &str) -> ChunkPackRef {
    ChunkPackRef {
        pack_id: pack_id.to_string(),
        payload_path: packs_dir.join(format!("{pack_id}.pack.zst")),
        index_path: packs_dir.join(format!("{pack_id}.index.json")),
    }
}

fn validate_locator(locator: &ChunkLocator) -> Result<()> {
    validate_hash_id("chunk id", &locator.chunk_id)?;
    validate_hash_id("pack id", &locator.pack_id)?;
    validate_hash_id("chunk pack index hash", &locator.index_hash)
}

fn validate_hash_id(label: &str, value: &str) -> Result<()> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(TorporError::Integrity(format!("invalid {label} {value:?}")));
    }
    Ok(())
}

fn ensure_parent_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

fn temp_locator_path(locator_path: &Path) -> PathBuf {
    let name = locator_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("chunk-locators.jsonl");
    locator_path.with_file_name(format!("{name}.{}.tmp", Uuid::new_v4()))
}
