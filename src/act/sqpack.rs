use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub struct Pack {
    base: PathBuf,
    entries: HashMap<u64, u32>,
}

fn jamcrc(text: &str) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in text.to_ascii_lowercase().bytes() {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB88320
            } else {
                crc >> 1
            };
        }
    }
    crc
}

fn path_hash(path: &str) -> u64 {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    ((jamcrc(folder) as u64) << 32) | jamcrc(name) as u64
}

fn le32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn be16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn be32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

impl Pack {
    pub fn open_exd(game_dir: &Path) -> std::io::Result<Self> {
        let base = game_dir.join("sqpack").join("ffxiv").join("0a0000");
        let index = std::fs::read(base.with_extension("win32.index"))?;
        let bad = || std::io::Error::other("unexpected sqpack index layout");

        if index.len() < 0x10 {
            return Err(bad());
        }

        let header = le32(&index, 0x0C) as usize;

        if index.len() < header + 0x10 {
            return Err(bad());
        }

        let files = le32(&index, header + 8) as usize;
        let size = le32(&index, header + 12) as usize;

        if index.len() < files + size {
            return Err(bad());
        }

        let mut entries = HashMap::with_capacity(size / 16);

        for offset in (files..files + size).step_by(16) {
            let hash = u64::from_le_bytes(index[offset..offset + 8].try_into().unwrap());
            entries.insert(hash, le32(&index, offset + 8));
        }

        Ok(Self { base, entries })
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let data = *self.entries.get(&path_hash(path))?;
        let dat = (data & 0xE) >> 1;
        let offset = ((data & 0xFFFF_FFF0) as u64) << 3;
        let mut file = File::open(self.base.with_extension(format!("win32.dat{dat}"))).ok()?;
        let mut head = [0u8; 24];

        file.seek(SeekFrom::Start(offset)).ok()?;
        file.read_exact(&mut head).ok()?;

        let header_size = le32(&head, 0) as u64;
        let blocks = le32(&head, 20) as usize;
        let mut table = vec![0u8; blocks * 8];
        file.read_exact(&mut table).ok()?;

        let mut out = Vec::new();

        for index in 0..blocks {
            let block = le32(&table, index * 8) as u64;
            file.seek(SeekFrom::Start(offset + header_size + block))
                .ok()?;

            let mut bh = [0u8; 16];
            file.read_exact(&mut bh).ok()?;
            let compressed = le32(&bh, 8) as usize;
            let decompressed = le32(&bh, 12) as usize;

            if compressed == 32000 {
                let mut raw = vec![0u8; decompressed];
                file.read_exact(&mut raw).ok()?;
                out.extend(raw);
            } else {
                let mut raw = vec![0u8; compressed];
                file.read_exact(&mut raw).ok()?;
                out.extend(miniz_oxide::inflate::decompress_to_vec(&raw).ok()?);
            }
        }

        Some(out)
    }
}

pub struct Sheet {
    row_size: usize,
    columns: Vec<(u16, u16)>,
    rows: HashMap<u32, (usize, usize)>,
    pages: Vec<Vec<u8>>,
}

impl Sheet {
    pub fn load(pack: &Pack, name: &str) -> Option<Self> {
        let exh = pack.read(&format!("exd/{}.exh", name.to_ascii_lowercase()))?;

        if exh.get(..4)? != b"EXHF" {
            return None;
        }

        let row_size = be16(&exh, 6) as usize;
        let column_count = be16(&exh, 8) as usize;
        let page_count = be16(&exh, 10) as usize;
        let language_count = be16(&exh, 12) as usize;
        let mut offset = 0x20;

        let columns = (0..column_count)
            .map(|index| {
                (
                    be16(&exh, offset + index * 4),
                    be16(&exh, offset + index * 4 + 2),
                )
            })
            .collect();

        offset += column_count * 4;

        let page_starts: Vec<u32> = (0..page_count)
            .map(|index| be32(&exh, offset + index * 8))
            .collect();

        offset += page_count * 8;

        let has_text = (0..language_count).any(|index| {
            exh.get(offset + index * 2)
                .is_some_and(|&language| language != 0)
        });

        let suffix = if has_text { "_en" } else { "" };

        let mut rows = HashMap::new();
        let mut pages = Vec::new();

        for start in page_starts {
            let Some(exd) = pack.read(&format!(
                "exd/{}_{start}{suffix}.exd",
                name.to_ascii_lowercase()
            )) else {
                continue;
            };

            if exd.len() < 0x20 || &exd[..4] != b"EXDF" {
                continue;
            }

            let index_size = be32(&exd, 8) as usize;

            for index in 0..index_size / 8 {
                let at = 0x20 + index * 8;

                if at + 8 > exd.len() {
                    break;
                }

                let id = be32(&exd, at);
                let offset = be32(&exd, at + 4) as usize + 6;
                rows.insert(id, (pages.len(), offset));
            }

            pages.push(exd);
        }

        Some(Self {
            row_size,
            columns,
            rows,
            pages,
        })
    }

    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.rows.keys().copied()
    }

    pub fn string(&self, id: u32, column: usize) -> Option<String> {
        let &(page, start) = self.rows.get(&id)?;
        let &(kind, offset) = self.columns.get(column)?;

        if kind != 0 {
            return None;
        }

        let data = &self.pages[page];
        let at = start + offset as usize;
        let string_offset = be32(data.get(at..at + 4)?, 0) as usize;
        let start_offset = start + self.row_size + string_offset;
        let end = start_offset
            + data
                .get(start_offset..)?
                .iter()
                .position(|&byte| byte == 0)?;

        Some(se_string(&data[start_offset..end]))
    }

    pub fn int(&self, id: u32, column: usize) -> Option<i64> {
        let &(page, start) = self.rows.get(&id)?;
        let &(kind, offset) = self.columns.get(column)?;
        let data = &self.pages[page];
        let at = start + offset as usize;
        let bytes = data.get(at..)?;

        Some(match kind {
            2 => *bytes.first()? as i8 as i64,
            3 => *bytes.first()? as i64,
            4 => i16::from_be_bytes(bytes.get(..2)?.try_into().ok()?) as i64,
            5 => u16::from_be_bytes(bytes.get(..2)?.try_into().ok()?) as i64,
            6 => i32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as i64,
            7 => u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as i64,
            _ => return None,
        })
    }
}

impl Sheet {
    pub fn float(&self, id: u32, column: usize) -> Option<f32> {
        let &(page, start) = self.rows.get(&id)?;
        let &(kind, offset) = self.columns.get(column)?;

        if kind != 9 {
            return None;
        }

        let at = start + offset as usize;
        let bytes = self.pages[page].get(at..at + 4)?;
        Some(f32::from_be_bytes(bytes.try_into().ok()?))
    }
}

pub fn se_string(bytes: &[u8]) -> String {
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        if bytes[index] != 0x02 || index + 2 >= bytes.len() {
            out.push(bytes[index]);
            index += 1;
            continue;
        }

        match bytes[index + 1] {
            0x1F => out.push(b'-'),
            0x10 => out.push(b'\n'),
            _ => {}
        }

        index = macro_end(bytes, index);
    }

    String::from_utf8_lossy(&out).into_owned()
}

pub fn se_chat_text(bytes: &[u8]) -> String {
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        if bytes[index] == 0x02 && index + 2 < bytes.len() {
            index = macro_end(bytes, index);
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

pub fn se_columns(bytes: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let (mut start, mut index) = (0, 0);

    while index < bytes.len() {
        match bytes[index] {
            0x02 if index + 2 < bytes.len() => index = macro_end(bytes, index),
            0x1F => {
                out.push(&bytes[start..index]);
                index += 1;
                start = index;
            }
            _ => index += 1,
        }
    }

    if start < bytes.len() {
        out.push(&bytes[start..]);
    }

    out
}

fn macro_end(bytes: &[u8], start: usize) -> usize {
    let (len, mut cursor) = (bytes[start + 2] as usize, start + 3);

    let len = if len < 0xF0 {
        len.saturating_sub(1)
    } else {
        let flags = (len as u8).wrapping_add(1);
        let mut value = 0usize;

        for (shift, flag) in [(24, 8u8), (16, 4), (8, 2), (0, 1)] {
            if flags & flag != 0 {
                value |= (*bytes.get(cursor).unwrap_or(&0) as usize) << shift;
                cursor += 1;
            }
        }
        value
    };

    cursor + len + 1
}
