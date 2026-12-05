use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;

use uct_shared::record::{Reader, Record};

use crate::act::output;
use crate::meter::{Meter, Summary};

pub struct Splitter {
    meter: Meter,
    version: Option<String>,
    settings: Vec<String>,
    zone: Option<String>,
    map: Option<String>,
    primary: Option<String>,
    combatants: Vec<(String, String)>,
    party: Option<String>,
    stats: Option<String>,
    recent: VecDeque<(i64, String)>,
    at_start: Option<Vec<String>>,
    trailing: Option<(i64, PathBuf, Vec<String>)>,
    done: Vec<(PathBuf, Vec<String>)>,
}

impl Default for Splitter {
    fn default() -> Self {
        Self::new()
    }
}

impl Splitter {
    pub fn new() -> Self {
        Self {
            meter: Meter::light(),
            version: None,
            settings: Vec::new(),
            zone: None,
            map: None,
            primary: None,
            combatants: Vec::new(),
            party: None,
            stats: None,
            recent: VecDeque::new(),
            at_start: None,
            trailing: None,
            done: Vec::new(),
        }
    }

    pub fn feed(&mut self, line: &str) {
        let line = line.trim_end();
        let mut fields = line.split('|');
        let kind = fields.next().unwrap_or("");

        let time = fields
            .next()
            .and_then(crate::logline::parse_timestamp)
            .unwrap_or(0);

        let id = fields.next().unwrap_or("").to_string();

        if kind == "01"
            || self
                .trailing
                .as_ref()
                .is_some_and(|(end, _, _)| time - end > 15000)
        {
            self.end_trail();
        }

        match kind {
            "253" => {
                self.version = Some(line.to_string());
                self.settings.clear();
            }
            "249" => self.settings.push(line.to_string()),
            "01" => {
                self.meter.feed(line);
                self.collect(time);
                self.end_trail();
                self.zone = Some(line.to_string());
                self.map = None;
                self.combatants.clear();
                self.recent.clear();
                return;
            }
            "40" => self.map = Some(line.to_string()),
            "02" => self.primary = Some(line.to_string()),
            "03" => {
                self.combatants
                    .retain(|(combatant_id, _)| *combatant_id != id);
                self.combatants.push((id, line.to_string()));
            }
            "04" => self
                .combatants
                .retain(|(combatant_id, _)| *combatant_id != id),
            "11" => self.party = Some(line.to_string()),
            "12" => self.stats = Some(line.to_string()),
            _ => {}
        }

        self.recent.push_back((time, line.to_string()));
        self.meter.feed(line);

        if self.meter.in_encounter() {
            self.end_trail();
        } else if let Some((_, _, lines)) = &mut self.trailing
            && kind != "253"
            && kind != "249"
        {
            lines.push(line.to_string());
        }

        self.collect(time);

        if self.meter.in_encounter() && self.at_start.is_none() {
            self.at_start = Some(self.state());
        }

        if !self.meter.in_encounter() {
            while self
                .recent
                .front()
                .is_some_and(|(recent_time, _)| time - recent_time > 30000)
            {
                self.recent.pop_front();
            }
        }
    }

    pub fn idle(&self) -> bool {
        !self.meter.in_encounter()
            && self.trailing.is_none()
            && self.at_start.is_none()
            && self.done.is_empty()
    }

    pub fn save(&self, mut builder: Record) -> Record {
        let put = |inner_builder: Record, value: Option<&str>| match value {
            Some(text) => inner_builder
                .u8(1)
                .u32(text.len() as u32)
                .bytes(text.as_bytes()),
            None => inner_builder.u8(0),
        };

        builder = put(builder, self.version.as_deref()).u32(self.settings.len() as u32);

        for setting in &self.settings {
            builder = put(builder, Some(setting));
        }

        builder = put(builder, self.zone.as_deref());
        builder = put(builder, self.map.as_deref());
        builder = put(builder, self.primary.as_deref()).u32(self.combatants.len() as u32);

        for (id, line) in &self.combatants {
            builder = put(put(builder, Some(id)), Some(line));
        }

        builder = put(builder, self.party.as_deref());
        builder = put(builder, self.stats.as_deref()).u32(self.recent.len() as u32);

        for (time, line) in &self.recent {
            builder = put(builder.u64(*time as u64), Some(line));
        }

        builder.u8(self.meter.in_duty() as u8)
    }

    pub fn restore(reader: &mut Reader) -> Option<Self> {
        let get = |inner_reader: &mut Reader| -> Option<Option<String>> {
            match inner_reader.u8() {
                0 => Some(None),
                1 => {
                    let len = inner_reader.u32() as usize;
                    (len <= inner_reader.remaining())
                        .then(|| String::from_utf8_lossy(inner_reader.bytes(len)).into_owned())
                        .map(Some)
                }
                _ => None,
            }
        };

        let count = |inner_reader: &mut Reader| {
            let len = inner_reader.u32() as usize;
            (len <= inner_reader.remaining()).then_some(len)
        };

        let mut splitter = Self::new();
        splitter.version = get(reader)?;

        for _ in 0..count(reader)? {
            splitter.settings.push(get(reader)??);
        }

        splitter.zone = get(reader)?;
        splitter.map = get(reader)?;
        splitter.primary = get(reader)?;

        for _ in 0..count(reader)? {
            splitter.combatants.push((get(reader)??, get(reader)??));
        }

        splitter.party = get(reader)?;
        splitter.stats = get(reader)?;

        for _ in 0..count(reader)? {
            let time = reader.u64() as i64;
            splitter.recent.push_back((time, get(reader)??));
        }

        for line in splitter.state() {
            splitter.meter.feed(&line);
        }

        splitter.meter.take_history();
        splitter.meter.set_in_duty(reader.u8() != 0);
        Some(splitter)
    }

    pub fn resume(&self, meter: &mut Meter) {
        let start = self.at_start.clone().unwrap_or_else(|| self.state());

        for line in &start {
            meter.feed(line);
        }

        meter.set_in_duty(self.meter.in_duty());

        if self.at_start.is_some() {
            for (_, line) in &self.recent {
                meter.feed(line);
            }
        }
    }

    pub fn take(&mut self) -> Vec<(PathBuf, Vec<String>)> {
        std::mem::take(&mut self.done)
    }

    pub fn finish(&mut self) {
        self.end_trail();
    }

    fn end_trail(&mut self) {
        if let Some((_, path, file)) = self.trailing.take() {
            self.done.push((path, output::rehash(&file)));
        }
    }

    fn state(&self) -> Vec<String> {
        self.version
            .iter()
            .chain(&self.settings)
            .chain([&self.zone, &self.map, &self.primary].into_iter().flatten())
            .chain(self.combatants.iter().map(|(_, line)| line))
            .chain([&self.party, &self.stats].into_iter().flatten())
            .cloned()
            .collect()
    }

    fn collect(&mut self, time: i64) {
        let Some(past) = self.meter.take_history().pop() else {
            if !self.meter.in_encounter() {
                self.at_start = None;
            }
            return;
        };

        let before = self.at_start.take().unwrap_or_else(|| self.state());
        let snap = &past.summary;
        let from = snap.start_ms - 30000;

        let lines: Vec<String> = self
            .recent
            .iter()
            .filter(|(time, line)| {
                *time >= from && !line.starts_with("253|") && !line.starts_with("249|")
            })
            .map(|(_, line)| line.clone())
            .collect();

        self.recent.clear();

        if !snap.duty || lines.is_empty() {
            return;
        }

        let in_fight: HashSet<&str> = lines.iter().map(|line| body(line)).collect();
        let mut file: Vec<String> = before
            .into_iter()
            .filter(|line| !in_fight.contains(body(line)))
            .collect();

        file.extend(lines);
        self.end_trail();
        self.trailing = Some((time, fight_path(snap), file));
    }
}

fn body(line: &str) -> &str {
    line.rsplit_once('|').map_or(line, |(body, _)| body)
}

pub fn fights_dir() -> PathBuf {
    crate::source::log_dir().join("fights")
}

pub fn fight_path(snap: &Summary) -> PathBuf {
    fights_dir().join(file_name(snap))
}

fn file_name(snap: &Summary) -> String {
    let digits: String = snap.started.chars().filter(char::is_ascii_digit).collect();
    let (date, time) = digits.split_at(digits.len().min(8));
    let zone: String = snap
        .zone
        .chars()
        .map(|combatant| {
            if "<>:\"/\\|?*".contains(combatant) || combatant.is_control() {
                '_'
            } else {
                combatant
            }
        })
        .collect();

    let zone = zone.trim().trim_end_matches('.');

    let zone = if zone.is_empty() {
        "Unknown zone"
    } else {
        zone
    };

    format!("Network_uct_{date}_{time}_{zone}.log")
}

pub fn write(path: &std::path::Path, lines: &[String]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }

    let mut text = String::new();

    for line in lines {
        text.push_str(line);
        text.push_str("\r\n");
    }

    std::fs::write(path, text)
}
