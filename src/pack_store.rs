use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::chunk_store::Chunk;
use crate::{Result, TorporError};

pub const PACK_COMPRESSION_LEVEL: i32 = 22;
pub const CHUNK_PACK_FORMAT_VERSION: u32 = 2;
const CHUNK_PACK_COMPRESSION_LEVEL: i32 = 22;
const CHUNK_PACK_WINDOW_LOG: u32 = 31;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackRef {
    pub path: PathBuf,
    pub compressed_hash: String,
    pub plain_hash: String,
    pub plain_len: u64,
}

pub fn write_verified_pack(dir: &Path, payload: &[u8]) -> Result<PackRef> {
    fs::create_dir_all(dir)?;
    let plain_hash = blake3::hash(payload).to_hex().to_string();
    let compressed = zstd::stream::encode_all(Cursor::new(payload), PACK_COMPRESSION_LEVEL)?;
    let compressed_hash = blake3::hash(&compressed).to_hex().to_string();
    let path = dir.join(format!("{compressed_hash}.zst"));
    let pack = PackRef {
        path,
        compressed_hash,
        plain_hash,
        plain_len: payload.len() as u64,
    };

    if pack.path.exists() && read_verified_pack(&pack).is_ok() {
        return Ok(pack);
    }

    let temp_path = dir.join(format!("{}.{}.tmp", pack.compressed_hash, Uuid::new_v4()));
    if let Err(error) = fs::write(&temp_path, &compressed) {
        let _ = fs::remove_file(&temp_path);
        return Err(error.into());
    }
    let compressed_from_temp = match fs::read(&temp_path) {
        Ok(compressed_from_temp) => compressed_from_temp,
        Err(error) => {
            let _ = fs::remove_file(&temp_path);
            return Err(error.into());
        }
    };
    let decoded = match zstd::stream::decode_all(Cursor::new(compressed_from_temp)) {
        Ok(decoded) => decoded,
        Err(error) => {
            let _ = fs::remove_file(&temp_path);
            return Err(error.into());
        }
    };
    if decoded != payload {
        let _ = fs::remove_file(&temp_path);
        return Err(TorporError::Integrity(
            "pack verification round-trip mismatch".to_string(),
        ));
    }
    if pack.path.exists() {
        match read_verified_pack(&pack) {
            Ok(_) => {
                fs::remove_file(&temp_path)?;
                return Ok(pack);
            }
            Err(TorporError::Integrity(_)) => fs::remove_file(&pack.path)?,
            Err(error) => {
                let _ = fs::remove_file(&temp_path);
                return Err(error);
            }
        }
    }
    if let Err(error) = fs::rename(&temp_path, &pack.path) {
        let _ = fs::remove_file(&temp_path);
        return Err(error.into());
    }
    read_verified_pack(&pack)?;
    Ok(pack)
}

pub fn read_verified_pack(pack: &PackRef) -> Result<Vec<u8>> {
    let compressed = fs::read(&pack.path)?;
    let compressed_hash = blake3::hash(&compressed).to_hex().to_string();
    if compressed_hash != pack.compressed_hash {
        return Err(TorporError::Integrity(
            "compressed pack hash mismatch".to_string(),
        ));
    }
    let decoded = zstd::stream::decode_all(Cursor::new(compressed))?;
    if decoded.len() as u64 != pack.plain_len {
        return Err(TorporError::Integrity(
            "plain pack length mismatch".to_string(),
        ));
    }
    let plain_hash = blake3::hash(&decoded).to_hex().to_string();
    if plain_hash != pack.plain_hash {
        return Err(TorporError::Integrity(
            "plain pack hash mismatch".to_string(),
        ));
    }
    Ok(decoded)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkPackRef {
    pub pack_id: String,
    pub payload_path: PathBuf,
    pub index_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkPackIndex {
    pub pack_id: String,
    pub format_version: u32,
    pub compressed_hash: String,
    pub plain_hash: String,
    pub plain_len: u64,
    pub compression: ChunkPackCompression,
    pub chunks: Vec<ChunkPackChunk>,
    pub index_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkPackChunk {
    pub id: String,
    pub offset: u64,
    pub len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkPackCompression {
    pub codec: ChunkPackCodec,
    pub level: i32,
    pub frame_checksum: bool,
    pub long_distance_matching: bool,
    pub window_log: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChunkPackCodec {
    Zstd,
}

impl ChunkPackIndex {
    fn new(
        compressed_hash: String,
        plain_hash: String,
        plain_len: u64,
        compression: ChunkPackCompression,
        chunks: Vec<ChunkPackChunk>,
    ) -> Self {
        let pack_id = chunk_pack_id_for(&plain_hash, plain_len, &compression, &chunks);
        let mut index = Self {
            pack_id,
            format_version: CHUNK_PACK_FORMAT_VERSION,
            compressed_hash,
            plain_hash,
            plain_len,
            compression,
            chunks,
            index_hash: String::new(),
        };
        index.index_hash = chunk_pack_index_hash_for(&index);
        index
    }

    pub fn from_json_verified(json: &str) -> Result<Self> {
        let index: Self = serde_json::from_str(json)?;
        index.verify_integrity()?;
        Ok(index)
    }

    pub fn verify_integrity(&self) -> Result<()> {
        if self.format_version != CHUNK_PACK_FORMAT_VERSION {
            return Err(TorporError::Integrity(format!(
                "unsupported chunk pack format version {}",
                self.format_version
            )));
        }
        if self.compression != ChunkPackCompression::maxsafe_zstd() {
            return Err(TorporError::Integrity(
                "unsupported chunk pack compression settings".to_string(),
            ));
        }

        validate_hash_id("chunk pack id", &self.pack_id)?;
        validate_hash_id("compressed chunk pack hash", &self.compressed_hash)?;
        validate_hash_id("plain chunk pack hash", &self.plain_hash)?;
        validate_hash_id("chunk pack index hash", &self.index_hash)?;

        let expected_index_hash = chunk_pack_index_hash_for(self);
        if self.index_hash != expected_index_hash {
            return Err(TorporError::Integrity(
                "chunk pack index hash mismatch".to_string(),
            ));
        }

        let expected_pack_id = chunk_pack_id_for(
            &self.plain_hash,
            self.plain_len,
            &self.compression,
            &self.chunks,
        );
        if self.pack_id != expected_pack_id {
            return Err(TorporError::Integrity("chunk pack id mismatch".to_string()));
        }

        verify_chunk_pack_spans(&self.chunks, self.plain_len)
    }
}

impl ChunkPackCompression {
    fn maxsafe_zstd() -> Self {
        Self {
            codec: ChunkPackCodec::Zstd,
            level: CHUNK_PACK_COMPRESSION_LEVEL,
            frame_checksum: true,
            long_distance_matching: true,
            window_log: CHUNK_PACK_WINDOW_LOG,
        }
    }
}

pub fn write_verified_chunk_pack(dir: &Path, chunks: &[Chunk]) -> Result<ChunkPackRef> {
    fs::create_dir_all(dir)?;

    let (plain_payload, chunk_spans) = chunk_pack_payload(chunks)?;
    let compression = ChunkPackCompression::maxsafe_zstd();
    let compressed_payload = compress_chunk_pack_payload(&plain_payload, &compression)?;
    let index = ChunkPackIndex::new(
        blake3::hash(&compressed_payload).to_hex().to_string(),
        blake3::hash(&plain_payload).to_hex().to_string(),
        plain_payload.len() as u64,
        compression,
        chunk_spans,
    );
    let pack = chunk_pack_ref(dir, &index.pack_id);

    if verify_existing_chunk_pack_or_remove(&pack)? {
        return Ok(pack);
    }

    let temp_pack = temp_chunk_pack_ref(dir, &index.pack_id);
    if let Err(error) = write_chunk_pack_temps(&temp_pack, &compressed_payload, &index) {
        remove_chunk_pack_files(&temp_pack);
        return Err(error);
    }
    if let Err(error) = verify_chunk_pack(&temp_pack) {
        remove_chunk_pack_files(&temp_pack);
        return Err(error);
    }

    if let Err(error) = fs::rename(&temp_pack.payload_path, &pack.payload_path) {
        remove_chunk_pack_files(&temp_pack);
        return Err(error.into());
    }
    if let Err(error) = fs::rename(&temp_pack.index_path, &pack.index_path) {
        remove_chunk_pack_files(&temp_pack);
        let _ = fs::remove_file(&pack.payload_path);
        return Err(error.into());
    }

    verify_chunk_pack(&pack)?;
    Ok(pack)
}

pub fn read_verified_chunk_pack_index(path: &Path) -> Result<ChunkPackIndex> {
    ChunkPackIndex::from_json_verified(&fs::read_to_string(path)?)
}

pub fn verify_chunk_pack(pack: &ChunkPackRef) -> Result<ChunkPackIndex> {
    let index = read_verified_chunk_pack_index(&pack.index_path)?;
    let payload = read_verified_chunk_pack_payload(pack, &index)?;
    for chunk in &index.chunks {
        read_verified_chunk_from_payload(&payload, chunk)?;
    }
    Ok(index)
}

pub fn read_verified_chunk_from_pack(pack: &ChunkPackRef, chunk_id: &str) -> Result<Vec<u8>> {
    let index = read_verified_chunk_pack_index(&pack.index_path)?;
    let payload = read_verified_chunk_pack_payload(pack, &index)?;
    let chunk = index
        .chunks
        .iter()
        .find(|chunk| chunk.id == chunk_id)
        .ok_or_else(|| {
            TorporError::Integrity(format!("chunk {chunk_id:?} missing from chunk pack index"))
        })?;
    read_verified_chunk_from_payload(&payload, chunk)
}

fn chunk_pack_payload(chunks: &[Chunk]) -> Result<(Vec<u8>, Vec<ChunkPackChunk>)> {
    if chunks.is_empty() {
        return Err(TorporError::Integrity(
            "chunk pack requires at least one chunk".to_string(),
        ));
    }

    let mut unique_chunks = BTreeMap::new();
    for chunk in chunks {
        if chunk.len != chunk.bytes.len() {
            return Err(TorporError::Integrity(format!(
                "chunk length mismatch for {}",
                chunk.id
            )));
        }
        let actual_hash = blake3::hash(&chunk.bytes).to_hex().to_string();
        if chunk.id != actual_hash {
            return Err(TorporError::Integrity(format!(
                "chunk hash mismatch for {}",
                chunk.id
            )));
        }
        unique_chunks
            .entry(chunk.id.clone())
            .or_insert_with(|| chunk.bytes.clone());
    }

    let mut payload = Vec::new();
    let mut spans = Vec::with_capacity(unique_chunks.len());
    for (id, bytes) in unique_chunks {
        let offset = payload.len() as u64;
        let len = bytes.len() as u64;
        payload.extend_from_slice(&bytes);
        spans.push(ChunkPackChunk { id, offset, len });
    }

    Ok((payload, spans))
}

fn compress_chunk_pack_payload(
    payload: &[u8],
    compression: &ChunkPackCompression,
) -> Result<Vec<u8>> {
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), compression.level)?;
    encoder.include_checksum(compression.frame_checksum)?;
    encoder.long_distance_matching(compression.long_distance_matching)?;
    encoder.window_log(compression.window_log)?;
    encoder.write_all(payload)?;
    Ok(encoder.finish()?)
}

fn decompress_chunk_pack_payload(
    compressed: Vec<u8>,
    compression: &ChunkPackCompression,
) -> Result<Vec<u8>> {
    let mut decoder = zstd::stream::read::Decoder::new(Cursor::new(compressed))?;
    decoder.window_log_max(compression.window_log)?;
    let mut payload = Vec::new();
    decoder.read_to_end(&mut payload)?;
    Ok(payload)
}

fn write_chunk_pack_temps(
    temp_pack: &ChunkPackRef,
    compressed_payload: &[u8],
    index: &ChunkPackIndex,
) -> Result<()> {
    fs::write(&temp_pack.payload_path, compressed_payload)?;
    fs::write(&temp_pack.index_path, serde_json::to_string_pretty(index)?)?;
    Ok(())
}

fn verify_existing_chunk_pack_or_remove(pack: &ChunkPackRef) -> Result<bool> {
    if !pack.payload_path.exists() && !pack.index_path.exists() {
        return Ok(false);
    }

    match verify_chunk_pack(pack) {
        Ok(_) => Ok(true),
        Err(TorporError::Integrity(_) | TorporError::Json(_)) => {
            remove_chunk_pack_files(pack);
            Ok(false)
        }
        Err(TorporError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            remove_chunk_pack_files(pack);
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

fn read_verified_chunk_pack_payload(
    pack: &ChunkPackRef,
    index: &ChunkPackIndex,
) -> Result<Vec<u8>> {
    if pack.pack_id != index.pack_id {
        return Err(TorporError::Integrity(
            "chunk pack ref id mismatch".to_string(),
        ));
    }

    let compressed_payload = fs::read(&pack.payload_path)?;
    let compressed_hash = blake3::hash(&compressed_payload).to_hex().to_string();
    if compressed_hash != index.compressed_hash {
        return Err(TorporError::Integrity(
            "compressed chunk pack hash mismatch".to_string(),
        ));
    }

    let payload = decompress_chunk_pack_payload(compressed_payload, &index.compression)?;
    if payload.len() as u64 != index.plain_len {
        return Err(TorporError::Integrity(
            "plain chunk pack length mismatch".to_string(),
        ));
    }
    let plain_hash = blake3::hash(&payload).to_hex().to_string();
    if plain_hash != index.plain_hash {
        return Err(TorporError::Integrity(
            "plain chunk pack hash mismatch".to_string(),
        ));
    }

    Ok(payload)
}

fn read_verified_chunk_from_payload(payload: &[u8], chunk: &ChunkPackChunk) -> Result<Vec<u8>> {
    let end = chunk.offset.checked_add(chunk.len).ok_or_else(|| {
        TorporError::Integrity(format!("chunk {} range overflows chunk pack", chunk.id))
    })?;
    if end > payload.len() as u64 {
        return Err(TorporError::Integrity(format!(
            "chunk {} range exceeds chunk pack payload",
            chunk.id
        )));
    }

    let start = chunk.offset as usize;
    let end = end as usize;
    let bytes = payload[start..end].to_vec();
    if bytes.len() as u64 != chunk.len {
        return Err(TorporError::Integrity(format!(
            "chunk {} length mismatch inside chunk pack",
            chunk.id
        )));
    }
    let actual_hash = blake3::hash(&bytes).to_hex().to_string();
    if actual_hash != chunk.id {
        return Err(TorporError::Integrity(format!(
            "chunk {} hash mismatch inside chunk pack",
            chunk.id
        )));
    }

    Ok(bytes)
}

fn verify_chunk_pack_spans(chunks: &[ChunkPackChunk], plain_len: u64) -> Result<()> {
    if chunks.is_empty() {
        return Err(TorporError::Integrity(
            "chunk pack index has no chunks".to_string(),
        ));
    }

    let mut expected_offset = 0_u64;
    let mut previous_id = None;
    for chunk in chunks {
        validate_hash_id("chunk id", &chunk.id)?;
        if chunk.len == 0 {
            return Err(TorporError::Integrity(format!(
                "chunk {} has empty chunk pack span",
                chunk.id
            )));
        }
        if previous_id.is_some_and(|previous: &str| previous >= chunk.id.as_str()) {
            return Err(TorporError::Integrity(
                "chunk pack index chunks are not strictly sorted".to_string(),
            ));
        }
        if chunk.offset != expected_offset {
            return Err(TorporError::Integrity(format!(
                "chunk {} has non-contiguous chunk pack span",
                chunk.id
            )));
        }
        expected_offset = chunk.offset.checked_add(chunk.len).ok_or_else(|| {
            TorporError::Integrity(format!("chunk {} span overflows chunk pack", chunk.id))
        })?;
        if expected_offset > plain_len {
            return Err(TorporError::Integrity(format!(
                "chunk {} span exceeds chunk pack payload",
                chunk.id
            )));
        }
        previous_id = Some(chunk.id.as_str());
    }
    if expected_offset != plain_len {
        return Err(TorporError::Integrity(
            "chunk pack spans do not cover payload length".to_string(),
        ));
    }

    Ok(())
}

fn chunk_pack_ref(dir: &Path, pack_id: &str) -> ChunkPackRef {
    ChunkPackRef {
        pack_id: pack_id.to_string(),
        payload_path: dir.join(format!("{pack_id}.pack.zst")),
        index_path: dir.join(format!("{pack_id}.index.json")),
    }
}

fn temp_chunk_pack_ref(dir: &Path, pack_id: &str) -> ChunkPackRef {
    let temp_id = Uuid::new_v4();
    ChunkPackRef {
        pack_id: pack_id.to_string(),
        payload_path: dir.join(format!("{pack_id}.{temp_id}.pack.zst.tmp")),
        index_path: dir.join(format!("{pack_id}.{temp_id}.index.json.tmp")),
    }
}

fn remove_chunk_pack_files(pack: &ChunkPackRef) {
    let _ = fs::remove_file(&pack.payload_path);
    let _ = fs::remove_file(&pack.index_path);
}

fn validate_hash_id(label: &str, value: &str) -> Result<()> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(TorporError::Integrity(format!("invalid {label} {value:?}")));
    }
    Ok(())
}

fn chunk_pack_id_for(
    plain_hash: &str,
    plain_len: u64,
    compression: &ChunkPackCompression,
    chunks: &[ChunkPackChunk],
) -> String {
    canonical_hash(&ChunkPackIdPayload {
        format_version: CHUNK_PACK_FORMAT_VERSION,
        plain_hash,
        plain_len,
        compression,
        chunks,
    })
}

fn chunk_pack_index_hash_for(index: &ChunkPackIndex) -> String {
    canonical_hash(&ChunkPackIndexHashPayload {
        pack_id: &index.pack_id,
        format_version: index.format_version,
        compressed_hash: &index.compressed_hash,
        plain_hash: &index.plain_hash,
        plain_len: index.plain_len,
        compression: &index.compression,
        chunks: &index.chunks,
    })
}

fn canonical_hash(value: &impl Serialize) -> String {
    let bytes = serde_json::to_vec(value).expect("chunk pack integrity payload must serialize");
    blake3::hash(&bytes).to_hex().to_string()
}

#[derive(Serialize)]
struct ChunkPackIdPayload<'a> {
    format_version: u32,
    plain_hash: &'a str,
    plain_len: u64,
    compression: &'a ChunkPackCompression,
    chunks: &'a [ChunkPackChunk],
}

#[derive(Serialize)]
struct ChunkPackIndexHashPayload<'a> {
    pack_id: &'a str,
    format_version: u32,
    compressed_hash: &'a str,
    plain_hash: &'a str,
    plain_len: u64,
    compression: &'a ChunkPackCompression,
    chunks: &'a [ChunkPackChunk],
}
