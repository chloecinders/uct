use std::path::PathBuf;

pub fn raw_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Documents")
        .join("uct")
        .join("raw")
}

pub fn file_header(start_ms: u64) -> [u8; 16] {
    let mut header = [0u8; 16];
    header[..8].copy_from_slice(b"UCTRAW01");
    header[8..].copy_from_slice(&start_ms.to_le_bytes());
    header
}

pub fn parse_header(header: &[u8]) -> Option<u64> {
    if header.len() < 16 || &header[..8] != b"UCTRAW01" {
        return None;
    }

    Some(u64::from_le_bytes(header[8..16].try_into().unwrap()))
}

pub fn push_record(block: &mut Vec<u8>, record: &[u8]) {
    block.extend_from_slice(&(record.len() as u32).to_le_bytes());
    block.extend_from_slice(record);
}

pub fn encode_block(records: &[u8]) -> Vec<u8> {
    let compressed = miniz_oxide::deflate::compress_to_vec(records, 1);
    let mut out = Vec::with_capacity(8 + compressed.len());

    out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    out.extend_from_slice(&(records.len() as u32).to_le_bytes());
    out.extend_from_slice(&compressed);
    out
}

pub fn decode_block(data: &[u8]) -> Result<Option<(usize, Vec<u8>)>, String> {
    if data.len() < 8 {
        return Ok(None);
    }

    let compressed = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
    let raw = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;

    if raw > (64 << 20) {
        return Err(format!("block of {raw} bytes is too large"));
    }

    if data.len() < 8 + compressed {
        return Ok(None);
    }

    let records = miniz_oxide::inflate::decompress_to_vec_with_limit(&data[8..8 + compressed], raw)
        .map_err(|error| format!("bad block: {error:?}"))?;

    Ok(Some((8 + compressed, records)))
}

pub fn records(block: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;

    std::iter::from_fn(move || {
        let len = u32::from_le_bytes(block.get(at..at + 4)?.try_into().unwrap()) as usize;
        let record = block.get(at + 4..at + 4 + len)?;
        at += 4 + len;
        Some(record)
    })
}
