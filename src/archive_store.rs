use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path};

use uuid::Uuid;

use crate::fs_scan::FileEntry;
use crate::manifest::ArchiveRefSummary;
use crate::{Result, TorporError};

pub const WORKSPACE_ARCHIVE_NAME: &str = "workspace.tar.zst";
pub const WORKSPACE_ARCHIVE_COMPRESSION_LEVEL: i32 = 22;
const WORKSPACE_ARCHIVE_WINDOW_LOG: u32 = 31;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedFile {
    pub path: String,
    pub len: u64,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceArchiveFile {
    pub path: String,
    pub bytes: Vec<u8>,
}

pub fn write_workspace_archive(
    checkpoint_dir: &Path,
    entries: &[FileEntry],
) -> Result<ArchiveRefSummary> {
    fs::create_dir_all(checkpoint_dir)?;
    let temp_path = checkpoint_dir.join(format!("{WORKSPACE_ARCHIVE_NAME}.{}.tmp", Uuid::new_v4()));

    let result = write_workspace_archive_inner(checkpoint_dir, &temp_path, entries);
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

pub fn write_workspace_archive_from_files(
    archive_path: &Path,
    archive_manifest_path: &str,
    files: &[WorkspaceArchiveFile],
) -> Result<ArchiveRefSummary> {
    if let Some(parent) = archive_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    if archive_path.exists() {
        return Err(TorporError::Integrity(format!(
            "workspace archive already exists: {}",
            archive_path.display()
        )));
    }

    let temp_path = archive_path.with_file_name(format!(
        "{}.{}.tmp",
        archive_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(WORKSPACE_ARCHIVE_NAME),
        Uuid::new_v4()
    ));
    let result = write_workspace_archive_files_inner(&temp_path, archive_manifest_path, files);
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    let archive = result?;
    fs::rename(&temp_path, archive_path)?;
    read_verified_workspace_archive(archive_path, &archive)?;
    Ok(archive)
}

pub fn read_verified_workspace_archive(
    path: &Path,
    archive: &ArchiveRefSummary,
) -> Result<Vec<ArchivedFile>> {
    let compressed_hash = hash_file(path)?;
    if compressed_hash != archive.compressed_hash {
        return Err(TorporError::Integrity(
            "compressed workspace archive hash mismatch".to_string(),
        ));
    }

    let file = File::open(path)?;
    let mut decoder = zstd::stream::read::Decoder::new(file)?;
    decoder.window_log_max(WORKSPACE_ARCHIVE_WINDOW_LOG)?;
    let hashing_reader = HashingReader::new(decoder);
    let mut tar_archive = tar::Archive::new(hashing_reader);
    let mut files = Vec::new();

    {
        let entries = tar_archive.entries()?;
        for entry in entries {
            let mut entry = entry?;
            if !entry.header().entry_type().is_file() {
                return Err(TorporError::Integrity(
                    "workspace archive contains non-file entry".to_string(),
                ));
            }

            let path = normalize_archive_path(entry.path()?.as_ref())?;
            let mut hasher = blake3::Hasher::new();
            let mut len = 0_u64;
            let mut buffer = [0_u8; 64 * 1024];
            loop {
                let read = entry.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
                len += read as u64;
            }

            files.push(ArchivedFile {
                path,
                len,
                hash: hasher.finalize().to_hex().to_string(),
            });
        }
    }

    let mut hashing_reader = tar_archive.into_inner();
    io::copy(&mut hashing_reader, &mut io::sink())?;
    let (_decoder, plain_hash, plain_len) = hashing_reader.finish();
    if plain_len != archive.plain_len {
        return Err(TorporError::Integrity(
            "plain workspace archive length mismatch".to_string(),
        ));
    }
    if plain_hash != archive.plain_hash {
        return Err(TorporError::Integrity(
            "plain workspace archive hash mismatch".to_string(),
        ));
    }

    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

fn write_workspace_archive_files_inner(
    temp_path: &Path,
    archive_manifest_path: &str,
    files: &[WorkspaceArchiveFile],
) -> Result<ArchiveRefSummary> {
    let file = File::create(temp_path)?;
    let mut encoder = zstd::stream::write::Encoder::new(file, WORKSPACE_ARCHIVE_COMPRESSION_LEVEL)?;
    encoder.include_checksum(true)?;
    encoder.long_distance_matching(true)?;
    encoder.window_log(WORKSPACE_ARCHIVE_WINDOW_LOG)?;
    let hashing_writer = HashingWriter::new(encoder);
    let mut builder = tar::Builder::new(hashing_writer);

    for file in files {
        let normalized_path = normalize_archive_path(Path::new(&file.path))?;
        if normalized_path != file.path {
            return Err(TorporError::Integrity(format!(
                "workspace archive path is not normalized: {}",
                file.path
            )));
        }
        let mut header = tar::Header::new_gnu();
        header.set_size(file.bytes.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_cksum();
        let mut source = file.bytes.as_slice();
        builder.append_data(&mut header, file.path.as_str(), &mut source)?;
    }

    builder.finish()?;
    let hashing_writer = builder.into_inner()?;
    let (encoder, plain_hash, plain_len) = hashing_writer.finish();
    let file = encoder.finish()?;
    file.sync_all()?;
    drop(file);

    let compressed_hash = hash_file(temp_path)?;
    let archive = ArchiveRefSummary {
        path: archive_manifest_path.to_string(),
        compressed_hash,
        plain_hash,
        plain_len,
    };
    let verified = read_verified_workspace_archive(temp_path, &archive)?;
    verify_archive_matches_files(files, &verified)?;
    Ok(archive)
}

fn write_workspace_archive_inner(
    checkpoint_dir: &Path,
    temp_path: &Path,
    entries: &[FileEntry],
) -> Result<ArchiveRefSummary> {
    let file = File::create(temp_path)?;
    let mut encoder = zstd::stream::write::Encoder::new(file, WORKSPACE_ARCHIVE_COMPRESSION_LEVEL)?;
    encoder.include_checksum(true)?;
    encoder.long_distance_matching(true)?;
    encoder.window_log(WORKSPACE_ARCHIVE_WINDOW_LOG)?;
    let hashing_writer = HashingWriter::new(encoder);
    let mut builder = tar::Builder::new(hashing_writer);

    for entry in entries {
        let mut source = File::open(&entry.absolute_path)?;
        let mut header = tar::Header::new_gnu();
        header.set_size(entry.len);
        header.set_mode(0o644);
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_cksum();
        builder.append_data(&mut header, entry.relative_path.as_str(), &mut source)?;
    }

    builder.finish()?;
    let hashing_writer = builder.into_inner()?;
    let (encoder, plain_hash, plain_len) = hashing_writer.finish();
    let file = encoder.finish()?;
    file.sync_all()?;
    drop(file);

    let compressed_hash = hash_file(temp_path)?;
    let archive = ArchiveRefSummary {
        path: WORKSPACE_ARCHIVE_NAME.to_string(),
        compressed_hash,
        plain_hash,
        plain_len,
    };
    let verified = read_verified_workspace_archive(temp_path, &archive)?;
    verify_archive_matches_entries(entries, &verified)?;

    let archive_path = checkpoint_dir.join(WORKSPACE_ARCHIVE_NAME);
    if archive_path.exists() {
        return Err(TorporError::Integrity(format!(
            "workspace archive already exists: {}",
            archive_path.display()
        )));
    }
    fs::rename(temp_path, &archive_path)?;
    read_verified_workspace_archive(&archive_path, &archive)?;

    Ok(archive)
}

fn verify_archive_matches_files(
    files: &[WorkspaceArchiveFile],
    archived: &[ArchivedFile],
) -> Result<()> {
    let mut expected: Vec<_> = files
        .iter()
        .map(|file| ArchivedFile {
            path: file.path.clone(),
            len: file.bytes.len() as u64,
            hash: blake3::hash(&file.bytes).to_hex().to_string(),
        })
        .collect();
    expected.sort_by(|a, b| a.path.cmp(&b.path));

    if expected != archived {
        return Err(TorporError::Integrity(
            "workspace archive file manifest mismatch".to_string(),
        ));
    }

    Ok(())
}

fn verify_archive_matches_entries(entries: &[FileEntry], archived: &[ArchivedFile]) -> Result<()> {
    let expected: Vec<_> = entries
        .iter()
        .map(|entry| ArchivedFile {
            path: entry.relative_path.clone(),
            len: entry.len,
            hash: entry.content_hash.clone(),
        })
        .collect();

    if expected != archived {
        return Err(TorporError::Integrity(
            "workspace archive file manifest mismatch".to_string(),
        ));
    }

    Ok(())
}

fn hash_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn normalize_archive_path(path: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        let Component::Normal(part) = component else {
            return Err(TorporError::Integrity(format!(
                "unsafe workspace archive path {}",
                path.display()
            )));
        };
        if part == ".torpor" || part == ".git" {
            return Err(TorporError::Integrity(format!(
                "workspace archive path targets protected directory {}",
                path.display()
            )));
        }
        let part = part.to_str().ok_or_else(|| {
            TorporError::Integrity(format!(
                "workspace archive path is not valid UTF-8: {}",
                path.display()
            ))
        })?;
        parts.push(part);
    }

    if parts.is_empty() {
        return Err(TorporError::Integrity(
            "workspace archive path is empty".to_string(),
        ));
    }

    Ok(parts.join("/"))
}

struct HashingWriter<W> {
    inner: W,
    hasher: blake3::Hasher,
    len: u64,
}

impl<W> HashingWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: blake3::Hasher::new(),
            len: 0,
        }
    }

    fn finish(self) -> (W, String, u64) {
        (
            self.inner,
            self.hasher.finalize().to_hex().to_string(),
            self.len,
        )
    }
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buffer)?;
        self.hasher.update(&buffer[..written]);
        self.len += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct HashingReader<R> {
    inner: R,
    hasher: blake3::Hasher,
    len: u64,
}

impl<R> HashingReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            hasher: blake3::Hasher::new(),
            len: 0,
        }
    }

    fn finish(self) -> (R, String, u64) {
        (
            self.inner,
            self.hasher.finalize().to_hex().to_string(),
            self.len,
        )
    }
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buffer)?;
        self.hasher.update(&buffer[..read]);
        self.len += read as u64;
        Ok(read)
    }
}
