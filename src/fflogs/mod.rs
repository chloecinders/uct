pub mod client;
pub mod engine;

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use client::Client;
use engine::{Engine, Fights};

#[derive(Clone)]
pub struct Options {
    pub region: Value,
    pub visibility: Value,
    pub guild: Option<Value>,
    pub description: String,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Progress {
    pub read: f32,
    pub fights: u64,
    pub skipped: u64,
}

pub fn upload(
    client: &Client,
    log: &Path,
    options: &Options,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<String, String> {
    let size = std::fs::metadata(log)
        .map_err(|error| error.to_string())?
        .len();

    if size > 2500000000 {
        return Err("The log is over 2.5 GB, which FF Logs doesn't accept.".into());
    }

    let parser = client.parser()?;
    let mut engine = Engine::new(&parser.script)?;
    let now = client::now_ms();
    let code = client.create_report(&json!({
        "clientVersion": "9.3.33",
        "parserVersion": parser.version,
        "startTime": now,
        "endTime": now,
        "guildId": options.guild,
        "fileName": log.file_name().map(|name| name.to_string_lossy().into_owned()),
        "serverOrRegion": options.region,
        "visibility": options.visibility,
        "reportTagId": Value::Null,
        "description": options.description,
    }))?;

    let region = options.region.as_u64().unwrap_or(0) as u32;
    let mut segment = 1u64;
    let mut done = Progress::default();

    let result = read_parts(log, cancel, |part, position, end| {
        done.skipped += engine.parse_lines(part, region, &log.to_string_lossy(), position)?;
        if let Some(fights) = engine.collect(end)? {
            send(client, &code, &mut segment, &fights)?;
            done.fights += fights.fight_count;
        }

        done.read = if size == 0 {
            1.0
        } else {
            position as f32 / size as f32
        };

        progress(done);
        Ok(())
    });

    let ended = client.terminate_report(&code);
    result?;
    ended?;
    Ok(code)
}

fn send(client: &Client, code: &str, segment: &mut u64, fights: &Fights) -> Result<(), String> {
    client.set_master_table(code, *segment, &zip("log.txt", fights.master.as_bytes()))?;

    let mut parameters = json!({
        "startTime": fights.start_time,
        "endTime": fights.end_time,
        "isLiveLog": false,
        "isRealTime": false,
        "inProgressEventCount": 0,
        "segmentId": *segment,
    });

    if !fights.mythic.is_null() {
        parameters["mythic"] = fights.mythic.clone();
    }

    let next = client.add_segment(code, &parameters, &zip("log.txt", fights.fights.as_bytes()))?;

    if next > 0 {
        *segment = next;
    }

    Ok(())
}

fn read_parts(
    log: &Path,
    cancel: &AtomicBool,
    mut each: impl FnMut(&str, u64, bool) -> Result<(), String>,
) -> Result<(), String> {
    let file = std::fs::File::open(log).map_err(|error| error.to_string())?;
    let size = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    let mut reader = BufReader::with_capacity(1 << 20, file);
    let mut position = 0u64;
    let mut part = String::new();
    let mut line = Vec::new();

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Upload cancelled.".into());
        }

        part.clear();
        let mut count = 0;

        while count < 5000 {
            line.clear();
            let read_len = reader
                .read_until(b'\n', &mut line)
                .map_err(|error| error.to_string())?;

            if read_len == 0 {
                break;
            }

            position += read_len as u64;
            let text = String::from_utf8_lossy(&line);
            part.push_str(text.trim_end_matches(['\r', '\n']));
            part.push('\n');
            count += 1;
        }

        let end = count < 5000 || position >= size;
        each(&part, position, end)?;

        if end {
            return Ok(());
        }
    }
}

fn zip(name: &str, data: &[u8]) -> Vec<u8> {
    let compressed = miniz_oxide::deflate::compress_to_vec(data, 9);
    let crc = crc32fast::hash(data);
    let mut out = Vec::with_capacity(compressed.len() + 128);
    let name = name.as_bytes();
    let le16 = |out: &mut Vec<u8>, value: u16| out.extend_from_slice(&value.to_le_bytes());
    let le32 = |out: &mut Vec<u8>, value: u32| out.extend_from_slice(&value.to_le_bytes());

    le32(&mut out, 0x04034b50);
    le16(&mut out, 20);
    le16(&mut out, 0);
    le16(&mut out, 8);
    le16(&mut out, 0);
    le16(&mut out, 0x21);
    le32(&mut out, crc);
    le32(&mut out, compressed.len() as u32);
    le32(&mut out, data.len() as u32);
    le16(&mut out, name.len() as u16);
    le16(&mut out, 0);

    out.extend_from_slice(name);
    out.extend_from_slice(&compressed);

    let central = out.len() as u32;
    le32(&mut out, 0x02014b50);
    le16(&mut out, 20);
    le16(&mut out, 20);
    le16(&mut out, 0);
    le16(&mut out, 8);
    le16(&mut out, 0);
    le16(&mut out, 0x21);
    le32(&mut out, crc);
    le32(&mut out, compressed.len() as u32);
    le32(&mut out, data.len() as u32);
    le16(&mut out, name.len() as u16);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le32(&mut out, 0);
    le32(&mut out, 0);

    out.extend_from_slice(name);

    let central_size = out.len() as u32 - central;
    le32(&mut out, 0x06054b50);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, 1);
    le16(&mut out, 1);
    le32(&mut out, central_size);
    le32(&mut out, central);
    le16(&mut out, 0);

    out
}
