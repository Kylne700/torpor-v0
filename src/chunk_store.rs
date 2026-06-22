use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    pub id: String,
    pub offset: usize,
    pub len: usize,
    pub bytes: Vec<u8>,
}

pub fn chunk_bytes(bytes: &[u8]) -> Vec<Chunk> {
    if bytes.is_empty() {
        return Vec::new();
    }

    let chunker = fastcdc::v2020::FastCDC::new(bytes, 2 * 1024, 8 * 1024, 64 * 1024);
    chunker
        .map(|chunk| {
            let data = bytes[chunk.offset..chunk.offset + chunk.length].to_vec();
            Chunk {
                id: blake3::hash(&data).to_hex().to_string(),
                offset: chunk.offset,
                len: chunk.length,
                bytes: data,
            }
        })
        .collect()
}
