use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use uct_shared::rawlog;
use uct_shared::record::{Reader, Record};
use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE};

use crate::act::Tracker;
use crate::meter::{Boss, Detail, LogRange, Meter, Past, Snapshot, Summary};
use crate::split::Splitter;

pub fn spawn(meter: Arc<Mutex<Meter>>) {
    thread::spawn(move || game(&meter));
}

fn game(meter: &Arc<Mutex<Meter>>) {
    show_cached_history(meter);
    set_status(meter, "Loading names from the game's data");

    let mut names_error = None;
    let names = match crate::act::names::game_dir()
        .ok_or_else(|| "game folder not found".to_string())
        .and_then(|dir| crate::act::names::Names::load(&dir))
    {
        Ok(names) => Some(names),
        Err(error) => {
            names_error = Some(error);
            None
        }
    };

    let dir = rawlog::raw_dir();
    let mut streams: Vec<RawStream> = Vec::new();
    let mut last_scan: Option<Instant> = None;
    let mut live = false;
    let mut lines = Vec::new();
    let mut last_status = String::new();
    let mut open_error: Option<String> = None;

    loop {
        if last_scan.is_none_or(|scanned| scanned.elapsed() >= Duration::from_secs(1)) {
            last_scan = Some(Instant::now());

            let mut found: Vec<PathBuf> = std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "uctraw")
                })
                .filter(|path| !streams.iter().any(|stream| &stream.path == path))
                .collect();

            found.sort();

            for path in found {
                match RawStream::open(path.clone(), names.clone()) {
                    Ok(stream) => streams.push(stream),
                    Err(error) => open_error = Some(format!("{}: {error}", file_name(&path))),
                }
            }
        }

        let mut busy = false;

        for stream in &mut streams {
            busy |= stream.step(&mut lines);

            if !lines.is_empty() {
                if live {
                    let mut meter_guard = meter.lock().unwrap();
                    for line in &lines {
                        meter_guard.feed(line);
                    }
                }

                lines.clear();
            }
        }

        streams.retain_mut(|stream| !stream.finish_if_closed());

        if !live && !busy {
            live = true;

            if let Some(stream) = streams.last() {
                stream.splitter.resume(&mut meter.lock().unwrap());
            }

            load_history(meter);
        }

        let mut status = if !live {
            "Converting fights recorded while uct was closed".to_string()
        } else if streams.is_empty() {
            "No recording from the game yet".to_string()
        } else {
            String::new()
        };

        for error in streams
            .iter()
            .flat_map(|stream| [stream.error.as_ref(), stream.split_error.as_ref()])
            .flatten()
        {
            status += &format!(", {error}");
        }

        if let Some(error) = &open_error {
            status += &format!(", {error}");
        }

        if let Some(error) = &names_error {
            status += &format!(", names: {error}");
        }

        if status != last_status {
            set_status(meter, status.clone());
            last_status = status;
        }

        if !busy {
            thread::sleep(Duration::from_millis(50));
        }
    }
}

struct RawStream {
    path: PathBuf,
    file: File,
    pos: u64,
    pending: Vec<u8>,
    read_buf: Vec<u8>,
    written_until: u64,
    saved_pos: u64,
    last_save: Instant,
    last_checkpoint: Instant,
    checkpoint_pos: u64,
    last_closed_check: Instant,
    tracker: Tracker,
    log: GameLog,
    splitter: Splitter,
    error: Option<String>,
    split_error: Option<String>,
}

impl RawStream {
    fn open(path: PathBuf, names: Option<crate::act::names::Names>) -> std::io::Result<Self> {
        use std::os::windows::fs::OpenOptionsExt;

        let file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
            .open(&path)?;

        let written_until = std::fs::read_to_string(pos_path(&path))
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0);

        let mut tracker = Tracker::new();

        if let Some(names) = names {
            tracker.set_names(names);
        }

        let mut splitter = Splitter::new();
        let mut pos = 0;

        if let Some((at, checkpoint)) = load_checkpoint(&path, &mut tracker)
            && at <= file.metadata()?.len()
        {
            (&file).seek(SeekFrom::Start(at))?;
            pos = at;
            splitter = checkpoint;
        }

        Ok(Self {
            path,
            file,
            pos,
            pending: Vec::new(),
            read_buf: vec![0u8; 1 << 20],
            written_until,
            saved_pos: written_until,
            last_save: Instant::now(),
            last_checkpoint: Instant::now(),
            checkpoint_pos: pos,
            last_closed_check: Instant::now() - Duration::from_secs(5),
            tracker,
            log: GameLog::new("Network_uct_"),
            splitter,
            error: None,
            split_error: None,
        })
    }

    fn step(&mut self, out: &mut Vec<String>) -> bool {
        if self.error.is_some() {
            return false;
        }

        let read_count = if self.pos == 0 || !has_whole_block(&self.pending) {
            let read_count = self.file.read(&mut self.read_buf).unwrap_or(0);
            self.pending.extend_from_slice(&self.read_buf[..read_count]);
            read_count
        } else {
            0
        };

        if self.pos == 0 {
            let Some(start_ms) = rawlog::parse_header(&self.pending) else {
                if self.pending.len() >= 16 {
                    self.error = Some(format!("{} is not a uct raw file", file_name(&self.path)));
                }

                return false;
            };

            self.pending.drain(..16);
            self.pos = 16;
            let lines = self.tracker.start(start_ms as i64);
            self.emit(lines, out);
        }

        let mut consumed = 0;
        let mut blocks = 0;

        while blocks < 64 {
            let (used, records) = match rawlog::decode_block(&self.pending[consumed..]) {
                Ok(Some(block)) => block,
                Ok(None) => break,
                Err(error) => {
                    self.error = Some(format!("{}: {error}", file_name(&self.path)));
                    break;
                }
            };

            consumed += used;
            self.pos += used as u64;
            let mut lines = Vec::new();

            for record in rawlog::records(&records) {
                lines.extend(self.tracker.handle(record));
            }

            self.emit(lines, out);
            blocks += 1;
        }
        self.pending.drain(..consumed);

        if self.pos != self.saved_pos && self.last_save.elapsed() >= Duration::from_secs(1) {
            self.save_pos();
        }

        if self.pos != self.checkpoint_pos
            && self.last_checkpoint.elapsed() >= Duration::from_secs(30)
            && self.splitter.idle()
        {
            self.save_checkpoint();
        }

        read_count > 0 || blocks > 0
    }

    fn emit(&mut self, lines: Vec<String>, out: &mut Vec<String>) {
        for line in &lines {
            self.splitter.feed(line);
        }

        for (path, fight) in self.splitter.take() {
            if let Err(error) = crate::split::write(&path, &fight) {
                self.split_error = Some(format!("{}: {error}", file_name(&path)));
            }
        }

        if self.pos <= self.written_until || lines.is_empty() {
            return;
        }

        let mut new = lines;
        self.log.write(&mut new, self.tracker.last_ms());
        out.extend(new);
    }

    fn save_checkpoint(&mut self) {
        self.last_checkpoint = Instant::now();
        let tracker = self.tracker.save();
        let builder = Record::new(1)
            .u64(self.pos)
            .u32(tracker.len() as u32)
            .bytes(&tracker);

        let data = self.splitter.save(builder).u32(0x55434B50).0;
        let path = checkpoint_path(&self.path);
        let tmp = path.with_extension("tmp");

        if std::fs::write(&tmp, data).is_ok() && std::fs::rename(&tmp, &path).is_ok() {
            self.checkpoint_pos = self.pos;
        }
    }

    fn save_pos(&mut self) {
        if std::fs::write(pos_path(&self.path), self.pos.to_string()).is_ok() {
            self.saved_pos = self.pos;
        }

        self.last_save = Instant::now();
    }

    fn finish_if_closed(&mut self) -> bool {
        if self.error.is_some() || self.last_closed_check.elapsed() < Duration::from_secs(5) {
            return false;
        }

        self.last_closed_check = Instant::now();

        let caught_up = self
            .file
            .metadata()
            .is_ok_and(|metadata| metadata.len() == self.pos + self.pending.len() as u64);

        if !caught_up || !hook_closed(&self.path) {
            return false;
        }

        if rawlog::decode_block(&self.pending).is_ok_and(|block| block.is_some()) {
            return false;
        }

        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(pos_path(&self.path));
        let _ = std::fs::remove_file(checkpoint_path(&self.path));

        true
    }
}

fn has_whole_block(data: &[u8]) -> bool {
    data.len() >= 8 && data.len() - 8 >= u32::from_le_bytes(data[..4].try_into().unwrap()) as usize
}

fn checkpoint_path(raw: &Path) -> PathBuf {
    let mut name = raw.as_os_str().to_owned();
    name.push(".state");

    PathBuf::from(name)
}

fn load_checkpoint(raw: &Path, tracker: &mut Tracker) -> Option<(u64, Splitter)> {
    let data = std::fs::read(checkpoint_path(raw)).ok()?;

    if data.first() != Some(&1) {
        return None;
    }

    let mut reader = Reader::new(&data);
    let pos = reader.u64();
    let len = reader.u32() as usize;

    if len > reader.remaining() || pos < 16 {
        return None;
    }

    let tracker_state = reader.bytes(len);
    let splitter = Splitter::restore(&mut reader)?;

    if reader.u32() != 0x55434B50 || reader.remaining() != 0 || !tracker.restore(tracker_state) {
        return None;
    }

    Some((pos, splitter))
}

fn pos_path(raw: &Path) -> PathBuf {
    let mut name = raw.as_os_str().to_owned();
    name.push(".pos");
    PathBuf::from(name)
}

fn hook_closed(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .append(true)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
        .open(path)
        .is_ok()
}

pub fn log_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Documents")
        .join("uct")
}

fn load_history(meter: &Arc<Mutex<Meter>>) {
    let mut files: Vec<(PathBuf, u64)> = std::fs::read_dir(log_dir())
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("Network_uct_") && name.ends_with(".log")
        })
        .filter_map(|entry| {
            Some((
                entry.path(),
                File::open(entry.path()).ok()?.metadata().ok()?.len(),
            ))
        })
        .collect();

    files.sort();
    let meter = meter.clone();

    thread::spawn(move || {
        let mut cache = read_history_cache();
        let mut scanned = Vec::new();
        let mut older = Vec::new();

        for (path, len) in files {
            let name = file_name(&path);
            let log = match cache.remove(&name) {
                Some(log) if log.len == len => log,
                Some(mut log) if log.len < len => {
                    log.found.retain(|past| {
                        range(past).is_some_and(|log_range| log_range.from < log.resume_from)
                    });

                    let more = scan_file(&path, len, log.resume_from, log.resume_seed, false);
                    log.found.extend(more.found);

                    ScannedLog {
                        found: log.found,
                        ..more
                    }
                }
                _ => scan_file(&path, len, 0, Vec::new(), true),
            };

            older.extend(log.found.iter().cloned());
            scanned.push((name, log));
        }

        write_history_cache(&scanned);
        let mut meter_guard = meter.lock().unwrap();
        meter_guard.set_file_history(older);
        meter_guard.set_processing(false);
    });
}

fn show_cached_history(meter: &Mutex<Meter>) {
    let mut cached: Vec<(String, ScannedLog)> = read_history_cache().into_iter().collect();
    cached.sort_by(|left, right| left.0.cmp(&right.0));

    let older: Vec<Past> = cached
        .into_iter()
        .filter(|(name, _)| log_dir().join(name).is_file())
        .flat_map(|(_, log)| log.found)
        .collect();

    let mut meter_guard = meter.lock().unwrap();
    meter_guard.set_processing(true);
    meter_guard.set_file_history(older);
}

struct ScannedLog {
    len: u64,
    resume_from: u64,
    resume_seed: Vec<String>,
    found: Vec<Past>,
}

fn range(past: &Past) -> Option<&LogRange> {
    match &past.detail {
        Detail::File(log_range) => Some(log_range),
        _ => None,
    }
}

fn history_cache_path() -> PathBuf {
    log_dir().join("history.cache")
}

fn write_history_cache(logs: &[(String, ScannedLog)]) {
    let path = history_cache_path();
    let tmp = path.with_extension("tmp");

    if std::fs::write(&tmp, encode_history(logs)).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

fn encode_history(logs: &[(String, ScannedLog)]) -> Vec<u8> {
    let put = |builder: Record, text: &str| builder.u32(text.len() as u32).bytes(text.as_bytes());
    let put_lines = |mut builder: Record, lines: &[String]| {
        builder = builder.u32(lines.len() as u32);
        for line in lines {
            builder = put(builder, line);
        }
        builder
    };

    let mut builder = Record::new(5).u32(logs.len() as u32);

    for (name, log) in logs {
        builder = put(builder, name).u64(log.len).u64(log.resume_from);
        builder = put_lines(builder, &log.resume_seed);

        let found: Vec<(&Past, &LogRange)> = log
            .found
            .iter()
            .filter_map(|past| Some((past, range(past)?)))
            .collect();

        builder = builder.u32(found.len() as u32);

        for (past, range) in found {
            let summary = &past.summary;
            builder = put(builder, &summary.zone);
            builder = put(builder, &summary.started)
                .u64(summary.start_ms as u64)
                .u8(summary.cleared as u8)
                .u8(summary.duty as u8)
                .u8(summary.incomplete as u8)
                .u64(summary.duration_secs)
                .u8(summary.job.is_some() as u8)
                .u8(summary.job.unwrap_or(0))
                .u64(range.from)
                .u64(range.to);

            builder = put_lines(builder, &range.seed);
            builder = put_lines(builder, &summary.party);
            let boss = summary.boss.clone().unwrap_or_default();

            builder = put(builder.u8(summary.boss.is_some() as u8), &boss.name)
                .u32(boss.hp_percent.to_bits())
                .u8(boss.phase);
        }
    }
    builder.u32(0x55434843).0
}

fn read_history_cache() -> HashMap<String, ScannedLog> {
    std::fs::read(history_cache_path())
        .map(|data| decode_history(&data))
        .unwrap_or_default()
}

fn decode_history(data: &[u8]) -> HashMap<String, ScannedLog> {
    if data.first() != Some(&5) {
        return HashMap::new();
    }

    let mut reader = Reader::new(data);
    let count = |inner_reader: &mut Reader| {
        let len = inner_reader.u32() as usize;
        (len <= inner_reader.remaining()).then_some(len)
    };

    let get = |inner_reader: &mut Reader| {
        let len = count(inner_reader)?;
        Some(String::from_utf8_lossy(inner_reader.bytes(len)).into_owned())
    };

    let get_lines = |inner_reader: &mut Reader| {
        (0..count(inner_reader)?)
            .map(|_| get(inner_reader))
            .collect::<Option<Vec<_>>>()
    };

    let parsed = (|| {
        let mut logs = HashMap::new();

        for _ in 0..count(&mut reader)? {
            let name = get(&mut reader)?;
            let len = reader.u64();
            let resume_from = reader.u64();
            let resume_seed = get_lines(&mut reader)?;
            let path = log_dir().join(&name);
            let mut found = Vec::new();

            for _ in 0..count(&mut reader)? {
                let mut summary = Summary {
                    zone: get(&mut reader)?,
                    started: get(&mut reader)?,
                    start_ms: reader.u64() as i64,
                    cleared: reader.u8() != 0,
                    duty: reader.u8() != 0,
                    incomplete: reader.u8() != 0,
                    duration_secs: reader.u64(),
                    job: {
                        let has = reader.u8() != 0;
                        let job = reader.u8();
                        has.then_some(job)
                    },
                    boss: None,
                    party: Vec::new(),
                };

                let from = reader.u64();
                let to = reader.u64();
                let seed = get_lines(&mut reader)?;
                summary.party = get_lines(&mut reader)?;
                let has_boss = reader.u8() != 0;

                let boss = Boss {
                    name: get(&mut reader)?,
                    hp_percent: f32::from_bits(reader.u32()),
                    phase: reader.u8(),
                };

                summary.boss = has_boss.then_some(boss);

                found.push(Past {
                    summary,
                    detail: Detail::File(Arc::new(LogRange {
                        path: path.clone(),
                        seed,
                        from,
                        to,
                    })),
                });
            }

            logs.insert(
                name,
                ScannedLog {
                    len,
                    resume_from,
                    resume_seed,
                    found,
                },
            );
        }
        (reader.u32() == 0x55434843 && reader.remaining() == 0).then_some(logs)
    })();
    parsed.unwrap_or_default()
}

fn scan_file(path: &Path, len: u64, from: u64, seed: Vec<String>, split: bool) -> ScannedLog {
    let mut scanned = ScannedLog {
        len,
        resume_from: from,
        resume_seed: seed.clone(),
        found: Vec::new(),
    };

    let Ok(mut file) = File::open(path) else {
        return scanned;
    };

    if file.seek(SeekFrom::Start(from)).is_err() {
        return scanned;
    }

    let mut old = Meter::light();

    for line in &seed {
        old.feed(line);
    }

    old.take_history();

    let mut splitter = Splitter::new();
    let line_of = |kind: &str| seed.iter().find(|line| line.starts_with(kind)).cloned();
    let (mut primary, mut stats) = (line_of("02|"), line_of("12|"));
    let mut zone_from = from;
    let mut seed = seed;
    let mut pos = from;
    let found = &mut scanned.found;

    let mut add = |old: &mut Meter, from: u64, to: u64, seed: &[String]| {
        for mut past in old.take_history() {
            past.detail = Detail::File(Arc::new(LogRange {
                path: path.to_path_buf(),
                seed: seed.to_vec(),
                from,
                to,
            }));
            found.push(past);
        }
    };

    for line in BufReader::new(file.take(len - from)).split(b'\n') {
        let Ok(line) = line else { break };
        let start = pos;
        pos += line.len() as u64 + 1;
        let text = String::from_utf8_lossy(&line);

        if split {
            splitter.feed(&text);

            for (fight, lines) in splitter.take() {
                if !fight.exists() {
                    let _ = crate::split::write(&fight, &lines);
                }
            }
        }

        let zone = old.zone_id();
        old.feed(&text);
        add(&mut old, zone_from, pos, &seed);

        if old.zone_id() != zone {
            zone_from = start;
            seed = primary.iter().chain(&stats).cloned().collect();
        }

        if text.starts_with("02|") {
            primary = Some(text.trim_end().to_string());
        } else if text.starts_with("12|") {
            stats = Some(text.trim_end().to_string());
        }
    }

    if split {
        splitter.finish();

        for (fight, lines) in splitter.take() {
            if !fight.exists() {
                let _ = crate::split::write(&fight, &lines);
            }
        }
    }

    old.finish();
    add(&mut old, zone_from, pos, &seed);
    scanned.resume_from = zone_from;
    scanned.resume_seed = seed;
    scanned
}

pub fn load_encounter(range: &LogRange, start_ms: i64) -> Option<Arc<Snapshot>> {
    let mut file = File::open(&range.path).ok()?;
    file.seek(SeekFrom::Start(range.from)).ok()?;
    let mut meter = Meter::default();

    for line in &range.seed {
        meter.feed(line);
    }

    for line in BufReader::new(file.take(range.to - range.from)).split(b'\n') {
        let Ok(line) = line else { break };
        meter.feed(&String::from_utf8_lossy(&line));
    }

    meter.finish();

    meter
        .take_history()
        .into_iter()
        .find(|past| past.summary.start_ms == start_ms)
        .and_then(|past| match past.detail {
            Detail::Loaded(snap) => Some(snap),
            _ => None,
        })
}

static WRITTEN: Mutex<Option<HashMap<i64, HashSet<u64>>>> = Mutex::new(None);

fn line_hash(line: &str) -> Option<u64> {
    u64::from_str_radix(line.trim_end().rsplit('|').next()?, 16).ok()
}

fn read_hashes(path: &Path) -> HashSet<u64> {
    let Ok(file) = File::open(path) else {
        return HashSet::new();
    };

    BufReader::new(file)
        .split(b'\n')
        .map_while(Result::ok)
        .filter_map(|line| line_hash(&String::from_utf8_lossy(&line)))
        .collect()
}

struct GameLog {
    prefix: &'static str,
    day: i64,
    file: Option<File>,
    error: Option<String>,
}

impl GameLog {
    fn new(prefix: &'static str) -> Self {
        Self {
            prefix,
            day: 0,
            file: None,
            error: None,
        }
    }

    fn write(&mut self, lines: &mut Vec<String>, time_ms: i64) {
        let time_ms = if time_ms == 0 {
            uct_shared::time::now_ms()
        } else {
            time_ms
        };

        let day = time_ms.div_euclid(86400000);
        let (year, month, day_of_month) = uct_shared::time::civil_from_days(day);
        let dir = log_dir();
        let path = dir.join(format!(
            "{}{year:04}{month:02}{day_of_month:02}.log",
            self.prefix
        ));

        {
            let mut written = WRITTEN.lock().unwrap();
            let seen = written
                .get_or_insert_with(HashMap::new)
                .entry(day)
                .or_insert_with(|| read_hashes(&path));
            lines.retain(|line| line_hash(line).is_none_or(|hash| seen.insert(hash)));
        }

        if lines.is_empty() {
            return;
        }

        if self.file.is_none() || day != self.day {
            self.day = day;
            self.file = None;

            match std::fs::create_dir_all(&dir).and_then(|_| {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
            }) {
                Ok(file) => {
                    self.file = Some(file);
                    self.error = None;
                }
                Err(error) => self.error = Some(error.to_string()),
            }
        }

        let Some(file) = self.file.as_mut() else {
            return;
        };

        let mut text = String::new();

        for line in lines.iter() {
            text.push_str(line);
            text.push_str("\r\n");
        }

        if let Err(error) = file.write_all(text.as_bytes()) {
            self.error = Some(error.to_string());
        }
    }
}

fn set_status(meter: &Mutex<Meter>, status: impl Into<String>) {
    meter.lock().unwrap().set_status(status);
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}
